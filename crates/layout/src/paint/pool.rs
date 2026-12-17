//! A persistent pool of raster threads, shared by a process.
//!
//! Threads are created once (never per frame). Work is a set of closures with
//! a [`Priority`]; the thread that waits for its work also runs it, so a pool
//! of zero threads is the caller alone. Work belongs to a [`Group`]: a waiting
//! thread only helps with the work of the group it waits for (not with another
//! tab's), and never with work of a lower priority than the one it waits for,
//! so a frame never ends up rastering prepaint tiles.
//!
//! Two ways to hand work in:
//! - [`RasterPool::scope`]: closures borrowing the caller's data, all done
//!   when `scope` returns (the closures' lifetime is erased inside; the
//!   scope's join is what makes that sound, as with `std::thread::scope`).
//! - [`Group::spawn`]: `'static` closures that may outlive the call (prepaint
//!   work finishing in the background); [`Group::wait_through`] waits for the
//!   urgent part.
//!
//! The pool does not look at what a closure does: a panic in one is caught
//! and counted, the thread goes on, and the closure's owner decides what the
//! missing result means.

use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

/// What a piece of work is for; lower runs first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Visible tiles of fixed and sticky layers (small, on top, in view).
    Fixed = 0,
    /// Visible tiles of the base layer and of scrollers.
    Visible = 1,
    /// Prepaint tiles in the scroll direction.
    Ahead = 2,
    /// Prepaint tiles behind and the far margin.
    Behind = 3,
}

const LEVELS: usize = 4;

impl Priority {
    fn level(self) -> usize {
        self as usize
    }
}

type Work = Box<dyn FnOnce() + Send + 'static>;

struct Task {
    group: u64,
    work: Work,
}

struct Queues {
    by_priority: [VecDeque<Task>; LEVELS],
}

struct Shared {
    queues: Mutex<Queues>,
    wake: Condvar,
    shutdown: AtomicBool,
    next_group: AtomicU64,
    ran_by_pool: AtomicU64,
    ran_by_callers: AtomicU64,
    panics: AtomicU64,
}

/// Counters over the life of a pool.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PoolStats {
    /// Pieces of work run by pool threads.
    pub by_pool: u64,
    /// Pieces of work run by the threads that waited for them.
    pub by_callers: u64,
    /// Pieces of work that panicked.
    pub panics: u64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic never happens while a pool lock is held (work runs outside
    // them); a poisoned lock still holds consistent data.
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// See the module documentation.
pub struct RasterPool {
    shared: Arc<Shared>,
    threads: usize,
}

impl RasterPool {
    /// A pool of `threads` raster threads (0: work runs on the waiting thread).
    pub fn new(threads: usize) -> RasterPool {
        let shared = Arc::new(Shared {
            queues: Mutex::new(Queues { by_priority: Default::default() }),
            wake: Condvar::new(),
            shutdown: AtomicBool::new(false),
            next_group: AtomicU64::new(1),
            ran_by_pool: AtomicU64::new(0),
            ran_by_callers: AtomicU64::new(0),
            panics: AtomicU64::new(0),
        });
        let mut started = 0;
        for i in 0..threads {
            let s = Arc::clone(&shared);
            // The caller's own raster counts as one more thread of the share.
            let share = threads + 1;
            let spawned = std::thread::Builder::new().name(format!("rh-raster-{i}")).stack_size(8 << 20).spawn(move || worker(s, share));
            if spawned.is_ok() {
                started += 1;
            }
        }
        RasterPool { shared, threads: started }
    }

    /// The process' pool: [`default_threads`] threads, created on first use.
    pub fn global() -> &'static RasterPool {
        static POOL: OnceLock<RasterPool> = OnceLock::new();
        POOL.get_or_init(|| RasterPool::new(default_threads()))
    }

    /// Raster threads (not counting callers).
    pub fn threads(&self) -> usize {
        self.threads
    }

    /// Work queued and not started, of all groups.
    pub fn queued(&self) -> usize {
        lock(&self.shared.queues).by_priority.iter().map(|d| d.len()).sum()
    }

    pub fn stats(&self) -> PoolStats {
        PoolStats {
            by_pool: self.shared.ran_by_pool.load(Ordering::Relaxed),
            by_callers: self.shared.ran_by_callers.load(Ordering::Relaxed),
            panics: self.shared.panics.load(Ordering::Relaxed),
        }
    }

    /// A new group of work.
    pub fn group(&self) -> Group {
        Group {
            shared: Arc::clone(&self.shared),
            state: Arc::new(GroupState { id: self.shared.next_group.fetch_add(1, Ordering::Relaxed), pending: Mutex::new([0; LEVELS]), done: Condvar::new() }),
        }
    }

    /// Run the work `f` hands to the scope, borrowing from the caller's
    /// stack, and return when all of it is done. The calling thread runs
    /// work too.
    pub fn scope<'env, R>(&self, f: impl FnOnce(&Scope<'_, 'env>) -> R) -> R {
        let group = self.group();
        let scope = Scope { group: &group, _env: std::marker::PhantomData };
        // The join also runs when `f` unwinds: the work borrows from the
        // frames above this one.
        struct Join<'a>(&'a Group);
        impl Drop for Join<'_> {
            fn drop(&mut self) {
                self.0.wait_through(Priority::Behind);
            }
        }
        let _join = Join(&group);
        f(&scope)
    }
}

impl Drop for RasterPool {
    fn drop(&mut self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        // Take the lock so no thread misses the flag between check and wait.
        drop(lock(&self.shared.queues));
        self.shared.wake.notify_all();
    }
}

fn worker(shared: Arc<Shared>, share: usize) {
    rabbithole_gfx::canvas_ext::set_thread_cache_share(share);
    loop {
        let task = {
            let mut q = lock(&shared.queues);
            loop {
                if shared.shutdown.load(Ordering::SeqCst) {
                    return;
                }
                if let Some(t) = q.by_priority.iter_mut().find_map(|d| d.pop_front()) {
                    break t;
                }
                q = shared.wake.wait(q).unwrap_or_else(|e| e.into_inner());
            }
        };
        shared.ran_by_pool.fetch_add(1, Ordering::Relaxed);
        (task.work)();
    }
}

/// Raster threads for this machine: `min(cores - 1, 4)` on Android,
/// `min(cores - 1, 6)` elsewhere; `RH_TILES_THREADS` overrides (0: none).
pub fn default_threads() -> usize {
    if let Some(n) = std::env::var("RH_TILES_THREADS").ok().and_then(|v| v.trim().parse::<usize>().ok()) {
        return n.min(32);
    }
    let cores = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let cap = if cfg!(target_os = "android") { 4 } else { 6 };
    cores.saturating_sub(1).min(cap)
}

struct GroupState {
    id: u64,
    /// Unfinished work per priority.
    pending: Mutex<[usize; LEVELS]>,
    done: Condvar,
}

/// Work handed to a pool together: see [`RasterPool::group`].
#[derive(Clone)]
pub struct Group {
    shared: Arc<Shared>,
    state: Arc<GroupState>,
}

impl Group {
    /// Queue `work`. It runs on a pool thread or on a thread waiting for
    /// this group. A panic in it is caught (and counted in the pool's stats).
    pub fn spawn(&self, priority: Priority, work: impl FnOnce() + Send + 'static) {
        self.push(priority, Box::new(work));
    }

    fn push(&self, priority: Priority, work: Work) {
        lock(&self.state.pending)[priority.level()] += 1;
        let state = Arc::clone(&self.state);
        let shared = Arc::clone(&self.shared);
        let wrapped: Work = Box::new(move || {
            if catch_unwind(AssertUnwindSafe(work)).is_err() {
                shared.panics.fetch_add(1, Ordering::Relaxed);
            }
            let mut p = lock(&state.pending);
            p[priority.level()] -= 1;
            drop(p);
            state.done.notify_all();
        });
        lock(&self.shared.queues).by_priority[priority.level()].push_back(Task { group: self.state.id, work: wrapped });
        self.shared.wake.notify_one();
    }

    /// Drop this group's work that has not started (its closures are
    /// dropped without running).
    pub fn cancel_queued(&self) {
        let dropped: Vec<(usize, Task)> = {
            let mut q = lock(&self.shared.queues);
            let mut out = Vec::new();
            for (level, d) in q.by_priority.iter_mut().enumerate() {
                let mut i = 0;
                while i < d.len() {
                    if d[i].group == self.state.id {
                        out.push((level, d.remove(i).unwrap()));
                    } else {
                        i += 1;
                    }
                }
            }
            out
        };
        let mut p = lock(&self.state.pending);
        for (level, _) in &dropped {
            p[*level] -= 1;
        }
        drop(p);
        drop(dropped);
        self.state.done.notify_all();
    }

    /// Unfinished work (queued or running).
    pub fn pending(&self) -> usize {
        lock(&self.state.pending).iter().sum()
    }

    /// Unfinished work of `priority` or more urgent.
    pub fn pending_through(&self, priority: Priority) -> usize {
        lock(&self.state.pending)[..=priority.level()].iter().sum()
    }

    /// Wait until all the work of `priority` or more urgent is done, running
    /// it on this thread meanwhile when no pool thread has taken it.
    pub fn wait_through(&self, priority: Priority) {
        loop {
            // Own work first, most urgent first.
            let task = {
                let mut q = lock(&self.shared.queues);
                q.by_priority[..=priority.level()].iter_mut().find_map(|d| d.iter().position(|t| t.group == self.state.id).and_then(|i| d.remove(i)))
            };
            if let Some(t) = task {
                self.shared.ran_by_callers.fetch_add(1, Ordering::Relaxed);
                (t.work)();
                continue;
            }
            let mut p = lock(&self.state.pending);
            // Everything wanted is running elsewhere, or done.
            if p[..=priority.level()].iter().sum::<usize>() == 0 {
                return;
            }
            // Work may have been queued meanwhile only by this group's
            // owner, which is this thread: nothing new can appear, so wait
            // for the running work to finish.
            while p[..=priority.level()].iter().sum::<usize>() > 0 {
                p = self.state.done.wait(p).unwrap_or_else(|e| e.into_inner());
            }
            return;
        }
    }
}

/// See [`RasterPool::scope`].
pub struct Scope<'scope, 'env: 'scope> {
    group: &'scope Group,
    _env: std::marker::PhantomData<&'env mut &'env ()>,
}

impl<'env> Scope<'_, 'env> {
    /// Queue `work`, which may borrow from outside the scope.
    pub fn spawn(&self, priority: Priority, work: impl FnOnce() + Send + 'env) {
        let boxed: Box<dyn FnOnce() + Send + 'env> = Box::new(work);
        // SAFETY: the scope waits for all its work before it returns, also
        // when unwinding (`RasterPool::scope`), so nothing the closure
        // borrows is gone while it can still run.
        let boxed: Work = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + 'env>, Work>(boxed) };
        self.group.push(priority, boxed);
    }
}

#[allow(dead_code)]
fn _assert_send_sync() {
    fn check<T: Send + Sync>() {}
    check::<RasterPool>();
    check::<Group>();
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn scope_runs_everything_with_borrowed_data() {
        for threads in [0, 1, 2, 4] {
            let pool = RasterPool::new(threads);
            let data: Vec<usize> = (0..500).collect();
            let sum = AtomicUsize::new(0);
            pool.scope(|s| {
                for chunk in data.chunks(7) {
                    s.spawn(Priority::Visible, || {
                        sum.fetch_add(chunk.iter().sum::<usize>(), Ordering::Relaxed);
                    });
                }
            });
            assert_eq!(sum.load(Ordering::Relaxed), 499 * 500 / 2, "{threads} threads");
        }
    }

    #[test]
    fn urgent_work_is_run_before_prepaint() {
        // No pool thread: the waiting thread runs the queue in priority order.
        let pool = RasterPool::new(0);
        let order = Mutex::new(Vec::new());
        pool.scope(|s| {
            for (i, p) in [(0, Priority::Behind), (1, Priority::Ahead), (2, Priority::Visible), (3, Priority::Fixed), (4, Priority::Visible)] {
                let order = &order;
                s.spawn(p, move || order.lock().unwrap().push(i));
            }
        });
        assert_eq!(*order.lock().unwrap(), vec![3, 2, 4, 1, 0]);
    }

    #[test]
    fn waiting_through_a_priority_leaves_the_rest_to_the_background() {
        let pool = RasterPool::new(0);
        let group = pool.group();
        let ran = Arc::new(AtomicUsize::new(0));
        for p in [Priority::Visible, Priority::Visible, Priority::Ahead, Priority::Behind] {
            let ran = Arc::clone(&ran);
            group.spawn(p, move || {
                ran.fetch_add(1, Ordering::Relaxed);
            });
        }
        group.wait_through(Priority::Visible);
        assert_eq!(ran.load(Ordering::Relaxed), 2, "only the urgent part ran");
        assert_eq!(group.pending(), 2);
        group.wait_through(Priority::Behind);
        assert_eq!(ran.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn background_work_finishes_on_pool_threads() {
        let pool = RasterPool::new(2);
        let group = pool.group();
        let ran = Arc::new(AtomicUsize::new(0));
        for _ in 0..50 {
            let ran = Arc::clone(&ran);
            group.spawn(Priority::Behind, move || {
                ran.fetch_add(1, Ordering::Relaxed);
            });
        }
        let t = std::time::Instant::now();
        while group.pending() > 0 && t.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(ran.load(Ordering::Relaxed), 50);
        assert!(pool.stats().by_pool > 0);
    }

    #[test]
    fn a_panic_in_work_does_not_kill_the_pool() {
        let pool = RasterPool::new(2);
        let ran = AtomicUsize::new(0);
        pool.scope(|s| {
            for i in 0..40 {
                let ran = &ran;
                s.spawn(Priority::Visible, move || {
                    if i % 5 == 0 {
                        panic!("deliberate test panic");
                    }
                    ran.fetch_add(1, Ordering::Relaxed);
                });
            }
        });
        assert_eq!(ran.load(Ordering::Relaxed), 32);
        assert_eq!(pool.stats().panics, 8);
        // The pool still works.
        let again = AtomicUsize::new(0);
        pool.scope(|s| {
            for _ in 0..10 {
                s.spawn(Priority::Fixed, || {
                    again.fetch_add(1, Ordering::Relaxed);
                });
            }
        });
        assert_eq!(again.load(Ordering::Relaxed), 10);
    }

    #[test]
    fn many_small_jobs_from_several_callers() {
        let pool = Arc::new(RasterPool::new(3));
        let total = Arc::new(AtomicUsize::new(0));
        let callers: Vec<_> = (0..4)
            .map(|_| {
                let (pool, total) = (Arc::clone(&pool), Arc::clone(&total));
                std::thread::spawn(move || {
                    for _ in 0..50 {
                        pool.scope(|s| {
                            for _ in 0..20 {
                                s.spawn(Priority::Visible, || {
                                    total.fetch_add(1, Ordering::Relaxed);
                                });
                            }
                        });
                    }
                })
            })
            .collect();
        for c in callers {
            c.join().unwrap();
        }
        assert_eq!(total.load(Ordering::Relaxed), 4 * 50 * 20);
    }
}
