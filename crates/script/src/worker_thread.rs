//! Dedicated workers on threads of their own.
//!
//! An embedder that can make an environment for another thread
//! ([`crate::HostEnv::worker_thread`]) gets its pages' dedicated workers run
//! there: a worker busy for half a second (a map decoding tiles, an app
//! decrypting its storage) then costs the page nothing but the delivery of
//! the answers. The realm is created, run and dropped on that thread; only
//! strings cross (the same serialized clones as between two realms of one
//! thread). Shared workers, workers of workers and workers of pages with a
//! controlling service worker stay on their owner's thread (see
//! `workers.rs`).

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rabbithole_net::csp::Violation;
use rabbithole_net::Url;

use crate::env::HostEnv;
use crate::ScriptHost;
use crate::workers::{WorkerInstance, WorkerSource};

/// What [`HostEnv::worker_thread`] gives a worker's thread.
pub struct WorkerThread {
    /// Makes the worker's outer environment, on its thread. The argument
    /// receives console messages (level, text).
    #[allow(clippy::type_complexity)]
    pub env: Box<dyn FnOnce(Box<dyn Fn(&str, &str)>) -> Box<dyn HostEnv> + Send>,
    /// Called (from the worker's thread) when there is something to pump;
    /// without it the owner polls while the worker is active.
    pub waker: Option<Arc<dyn Fn() + Send + Sync>>,
}

/// Stack of a worker's thread: deep script recursion ends in the engine's
/// RangeError first (reserved address space, not memory).
const STACK: usize = 256 * 1024 * 1024;

pub(crate) enum ToWorker {
    Message(String),
    /// Runs between two tasks (see [`ThreadWorker::ask`]).
    Inspect(Box<dyn FnOnce(&mut ScriptHost) + Send>),
}

pub(crate) enum FromWorker {
    Message(String),
    Violations(Vec<(Violation, Url)>),
    Log(String, String),
    /// The worker closed itself, never loaded or died.
    Closed,
}

#[derive(Default)]
struct Shared {
    /// Something was sent since the owner last looked.
    mail: AtomicBool,
    /// Tasks the thread is done with (its start counts as one).
    done: AtomicU64,
    /// The worker waits for a timer or a connection of its own.
    timers: AtomicBool,
    /// The worker is gone for its owner.
    stop: AtomicBool,
}

/// The owner's end of a worker's thread.
pub(crate) struct ThreadWorker {
    pub id: u32,
    to: Sender<ToWorker>,
    from: Receiver<FromWorker>,
    shared: Arc<Shared>,
    /// Tasks given to the thread (its start counts as one).
    sent: u64,
    polled: bool,
    /// Received, not yet delivered (deliveries have a time budget).
    pub arrived: VecDeque<FromWorker>,
}

impl Drop for ThreadWorker {
    fn drop(&mut self) {
        // The task under way ends by itself (or by the script watchdog).
        self.shared.stop.store(true, Ordering::Relaxed);
    }
}

impl ThreadWorker {
    /// Start the worker; `None` when there is no thread to be had.
    pub fn start(id: u32, thread: WorkerThread, source: WorkerSource) -> Option<ThreadWorker> {
        let (to, inbox) = channel();
        let (out, from) = channel();
        let shared = Arc::new(Shared::default());
        let WorkerThread { env, waker } = thread;
        let polled = waker.is_none();
        let theirs = shared.clone();
        std::thread::Builder::new()
            .name(format!("rabbithole-worker-{id}"))
            .stack_size(STACK)
            .spawn(move || {
                let end = End(Post { out, shared: theirs, waker });
                let log = end.0.clone();
                let mut env = env(Box::new(move |level, text| log.send(FromWorker::Log(level.into(), text.into()))));
                run(&mut *env, source, inbox, &end.0);
            })
            .ok()?;
        Some(ThreadWorker { id, to, from, shared, sent: 1, polled, arrived: VecDeque::new() })
    }

    pub fn send(&mut self, text: String) {
        self.give(ToWorker::Message(text));
    }

    /// Have `f` look at the worker's heap between two tasks. The answer
    /// comes when the worker gets to it.
    pub fn ask<T: Send + 'static>(&mut self, f: impl FnOnce(&mut ScriptHost) -> T + Send + 'static) -> Receiver<T> {
        let (tx, rx) = channel();
        self.give(ToWorker::Inspect(Box::new(move |host| {
            let _ = tx.send(f(host));
        })));
        rx
    }

    fn give(&mut self, task: ToWorker) {
        if self.to.send(task).is_ok() {
            self.sent += 1;
        }
    }

    /// Take in what the thread has sent.
    pub fn receive(&mut self) {
        if !self.shared.mail.swap(false, Ordering::AcqRel) {
            return;
        }
        loop {
            match self.from.try_recv() {
                Ok(m) => self.arrived.push_back(m),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
            }
        }
    }

    pub fn has_mail(&self) -> bool {
        !self.arrived.is_empty() || self.shared.mail.load(Ordering::Acquire)
    }

    /// An owner nobody wakes has to look again soon.
    pub fn needs_polling(&self) -> bool {
        self.polled && (self.shared.done.load(Ordering::Acquire) < self.sent || self.shared.timers.load(Ordering::Acquire))
    }
}

/// The thread's end of the channel to the owner.
#[derive(Clone)]
struct Post {
    out: Sender<FromWorker>,
    shared: Arc<Shared>,
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl Post {
    fn send(&self, message: FromWorker) {
        if self.shared.stop.load(Ordering::Relaxed) || self.out.send(message).is_err() {
            return;
        }
        // One wake for all that is waiting.
        if !self.shared.mail.swap(true, Ordering::AcqRel) {
            if let Some(wake) = &self.waker {
                wake();
            }
        }
    }
}

/// Tells the owner when the thread ends, however it does.
struct End(Post);

impl Drop for End {
    fn drop(&mut self) {
        self.0.send(FromWorker::Closed);
    }
}

fn run(env: &mut dyn HostEnv, source: WorkerSource, inbox: Receiver<ToWorker>, post: &Post) {
    let failure = source.failure();
    let (worker, violations) = WorkerInstance::load(env, source);
    if !violations.is_empty() {
        post.send(FromWorker::Violations(violations));
    }
    let Some(mut worker) = worker else {
        post.send(FromWorker::Message(failure));
        return;
    };
    let shared = &post.shared;
    let mut waiting: VecDeque<ToWorker> = VecDeque::new();
    // Tasks finished; the start is over after the first turn.
    let mut done = 1;
    let mut last_ran = Instant::now();
    let mut collect = false;
    loop {
        if shared.stop.load(Ordering::Relaxed) {
            return;
        }
        // One message a turn: its answers leave before the next one runs.
        let task = waiting.pop_front();
        done += task.is_some() as u64;
        match task {
            Some(ToWorker::Message(text)) => worker.inbox.push(text),
            Some(ToWorker::Inspect(f)) => f(&mut worker.host),
            None => {}
        }
        let now = env.now_ms();
        let turn = worker.turn(env, now);
        for text in turn.out {
            post.send(FromWorker::Message(text));
        }
        if turn.closing {
            return;
        }
        if turn.progress {
            (last_ran, collect) = (Instant::now(), true);
        }
        while let Ok(m) = inbox.try_recv() {
            waiting.push_back(m);
        }
        let due = worker.host.next_due();
        shared.timers.store(due.is_some(), Ordering::Release);
        // Everything the tasks sent is in the owner's mail by now.
        shared.done.store(done, Ordering::Release);
        if !waiting.is_empty() || worker.host.has_worker_work() {
            continue;
        }
        let mut wait = due.map(|due| Duration::from_secs_f64((due - env.now_ms()).clamp(0.0, 1.0e7) / 1000.0));
        let mut sooner = |d: Duration| wait = Some(wait.map_or(d, |w| w.min(d)));
        if worker.host.gc_work_pending() {
            sooner(Duration::from_millis(16));
        } else if collect {
            // Quiet for a while: the collector may finish its work.
            if last_ran.elapsed() >= Duration::from_secs(1) {
                collect = worker.host.gc_idle(Instant::now() + Duration::from_millis(20));
                sooner(Duration::from_millis(if collect { 1 } else { 1000 }));
            } else {
                sooner(Duration::from_millis(1000));
            }
        }
        let message = match wait {
            Some(wait) => inbox.recv_timeout(wait),
            None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match message {
            Ok(m) => waiting.push_back(m),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Blob URLs a worker can fetch: bytes and type.
pub(crate) type Blobs = HashMap<String, (Vec<u8>, String)>;

/// Uncaught errors of a worker, kept until its turn ends.
pub(crate) type Errors = Rc<RefCell<Vec<String>>>;
