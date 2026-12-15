//! Diagnostic: sample live allocations by call site (feature `alloc-sample`).
//!
//! Every thread counts the bytes it allocates; each time the count passes
//! the sampling interval, the block is recorded with its call stack (read
//! by walking frame pointers, so build with `-C force-frame-pointers=yes`)
//! in a fixed table, and removed again when it is freed. [`dump_samples`]
//! writes the stacks of the blocks still live, with the bytes they stand
//! for, as raw addresses (symbolize them offline against an unstripped
//! build). Nothing here allocates. Without the feature everything is a
//! no-op that compiles away.

#[cfg(not(all(feature = "alloc-sample", any(all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "aarch64")), all(target_os = "macos", target_arch = "aarch64")))))]
mod imp {
    #[inline(always)]
    pub fn on_alloc(_p: *mut u8, _size: usize) {}
    #[inline(always)]
    pub fn on_free(_p: *mut u8) {}
    /// Start sampling about every `interval` bytes (needs the `alloc-sample` feature on Linux).
    pub fn sample_start(_interval: usize) {}
    /// Write the live sampled stacks to `path.N` (N counts the dumps); returns whether it did.
    pub fn dump_samples(_path: &str) -> bool {
        false
    }
}

#[cfg(all(feature = "alloc-sample", any(all(any(target_os = "linux", target_os = "android"), any(target_arch = "x86_64", target_arch = "aarch64")), all(target_os = "macos", target_arch = "aarch64"))))]
mod imp {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    const DEPTH: usize = 28;
    const SLOTS: usize = 1 << 20;
    const STACKS: usize = 1 << 17;
    const FOREIGN: usize = 4096;
    const BLOOM_BITS: usize = 1 << 24;

    static INTERVAL: AtomicUsize = AtomicUsize::new(0);
    static LOCK: AtomicBool = AtomicBool::new(false);
    static BLOOM: [AtomicUsize; BLOOM_BITS / 64] = [const { AtomicUsize::new(0) }; BLOOM_BITS / 64];

    struct Tables {
        ptr: [usize; SLOTS],
        weight: [usize; SLOTS],
        stack: [u32; SLOTS],
        tname: [[u8; 16]; SLOTS],
        stack_ips: [[usize; DEPTH]; STACKS],
        stack_hash: [u64; STACKS],
        nstacks: usize,
        lost: usize,
        /// Sampled blocks freed by a thread other than the one that allocated
        /// them: (stack, allocating thread, freeing thread, weight, count).
        foreign: [(u32, [u8; 16], [u8; 16], usize, usize); FOREIGN],
    }
    struct Shared(std::cell::UnsafeCell<Tables>);
    // SAFETY: every access holds LOCK.
    unsafe impl Sync for Shared {}
    static T: Shared = Shared(std::cell::UnsafeCell::new(Tables {
        ptr: [0; SLOTS],
        weight: [0; SLOTS],
        stack: [0; SLOTS],
        tname: [[0; 16]; SLOTS],
        stack_ips: [[0; DEPTH]; STACKS],
        stack_hash: [0; STACKS],
        nstacks: 0,
        lost: 0,
        foreign: [(0, [0; 16], [0; 16], 0, 0); FOREIGN],
    }));
    const TOMB: usize = 1;

    thread_local! {
        static COUNTDOWN: Cell<isize> = const { Cell::new(0) };
        static BUSY: Cell<bool> = const { Cell::new(false) };
        static BOUNDS: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
        static TNAME: Cell<Option<[u8; 16]>> = const { Cell::new(None) };
        static DUMPS: Cell<usize> = const { Cell::new(0) };
    }

    fn lock() {
        while LOCK.compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed).is_err() {
            std::hint::spin_loop();
        }
    }
    fn unlock() {
        LOCK.store(false, Ordering::Release);
    }
    #[inline]
    fn hash(p: usize) -> usize {
        ((p >> 3).wrapping_mul(0x9E37_79B9_7F4A_7C15)) >> 20
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    extern "C" {
        fn pthread_self() -> usize;
        fn pthread_getattr_np(t: usize, attr: *mut [u64; 8]) -> i32;
        fn pthread_attr_getstack(attr: *const [u64; 8], addr: *mut usize, size: *mut usize) -> i32;
        fn pthread_attr_destroy(attr: *mut [u64; 8]) -> i32;
    }
    #[cfg(target_os = "macos")]
    extern "C" {
        fn pthread_self() -> usize;
        fn pthread_get_stackaddr_np(t: usize) -> usize;
        fn pthread_get_stacksize_np(t: usize) -> usize;
    }

    #[cfg(target_os = "macos")]
    extern "C" {
        fn pthread_getname_np(t: usize, buf: *mut u8, len: usize) -> i32;
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    extern "C" {
        fn prctl(option: i32, arg2: usize, ...) -> i32;
    }

    fn thread_name() -> [u8; 16] {
        if let Ok(Some(n)) = TNAME.try_with(|n| n.get()) {
            return n;
        }
        let mut buf = [0u8; 16];
        // SAFETY: fills a 16-byte buffer for the calling thread.
        #[cfg(target_os = "macos")]
        unsafe {
            pthread_getname_np(pthread_self(), buf.as_mut_ptr(), 16)
        };
        // SAFETY: PR_GET_NAME fills 16 bytes for the calling thread.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        unsafe {
            prctl(16, buf.as_mut_ptr() as usize)
        };
        let _ = TNAME.try_with(|n| n.set(Some(buf)));
        buf
    }

    fn stack_bounds() -> (usize, usize) {
        let b = BOUNDS.with(|b| b.get());
        if b.1 != 0 {
            return b;
        }
        let mut r = (0usize, usize::MAX);
        // SAFETY: plain libc calls on this thread's own attributes.
        #[cfg(any(target_os = "linux", target_os = "android"))]
        unsafe {
            let mut attr = [0u64; 8];
            if pthread_getattr_np(pthread_self(), &mut attr) == 0 {
                let (mut addr, mut size) = (0usize, 0usize);
                if pthread_attr_getstack(&attr, &mut addr, &mut size) == 0 && addr != 0 {
                    r = (addr, addr + size);
                }
                pthread_attr_destroy(&mut attr);
            }
        }
        // SAFETY: as above.
        #[cfg(target_os = "macos")]
        unsafe {
            let t = pthread_self();
            let (top, size) = (pthread_get_stackaddr_np(t), pthread_get_stacksize_np(t));
            if top != 0 && size != 0 {
                r = (top - size, top);
            }
        }
        BOUNDS.with(|b| b.set(r));
        r
    }

    #[inline(never)]
    fn capture(out: &mut [usize; DEPTH]) -> u64 {
        let (lo, hi) = stack_bounds();
        let mut fp: usize;
        // SAFETY: reads the frame-pointer register only.
        unsafe {
            #[cfg(target_arch = "x86_64")]
            std::arch::asm!("mov {}, rbp", out(reg) fp);
            #[cfg(target_arch = "aarch64")]
            std::arch::asm!("mov {}, x29", out(reg) fp);
        }
        let mut n = 0;
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        while n < DEPTH && fp >= lo && fp + 16 <= hi && fp % 8 == 0 {
            // SAFETY: fp lies inside this thread's stack.
            let (next, ret) = unsafe { (*(fp as *const usize), *((fp + 8) as *const usize)) };
            if ret == 0 {
                break;
            }
            out[n] = ret;
            h = (h ^ ret as u64).wrapping_mul(0x100_0000_01b3);
            n += 1;
            if next <= fp {
                break;
            }
            fp = next;
        }
        for x in out.iter_mut().skip(n) {
            *x = 0;
        }
        h | 1
    }

    pub fn sample_start(interval: usize) {
        INTERVAL.store(interval.max(256), Ordering::Relaxed);
    }

    #[inline]
    pub fn on_alloc(p: *mut u8, size: usize) {
        let iv = INTERVAL.load(Ordering::Relaxed);
        if iv == 0 || p.is_null() {
            return;
        }
        let hit = COUNTDOWN.try_with(|c| {
            let v = c.get() - size as isize;
            if v < 0 {
                c.set(iv as isize);
                true
            } else {
                c.set(v);
                false
            }
        });
        if hit == Ok(true) {
            record(p as usize, size, iv);
        }
    }

    #[cold]
    #[inline(never)]
    fn record(p: usize, size: usize, iv: usize) {
        if BUSY.try_with(|b| b.replace(true)) != Ok(false) {
            return;
        }
        let mut ips = [0usize; DEPTH];
        let h = capture(&mut ips);
        let tn = thread_name();
        let weight = size.max(iv);
        lock();
        // SAFETY: LOCK is held.
        let t = unsafe { &mut *T.0.get() };
        // Find or add the stack.
        let mut i = (h as usize) % STACKS;
        let mut sid = None;
        for _ in 0..STACKS {
            if t.stack_hash[i] == h && t.stack_ips[i] == ips {
                sid = Some(i);
                break;
            }
            if t.stack_hash[i] == 0 {
                t.stack_hash[i] = h;
                t.stack_ips[i] = ips;
                t.nstacks += 1;
                sid = Some(i);
                break;
            }
            i = (i + 1) % STACKS;
        }
        let mut placed = false;
        if let Some(sid) = sid {
            let mut j = hash(p) & (SLOTS - 1);
            for _ in 0..SLOTS {
                if t.ptr[j] == 0 || t.ptr[j] == TOMB {
                    t.ptr[j] = p;
                    t.weight[j] = weight;
                    t.stack[j] = sid as u32;
                    t.tname[j] = tn;
                    placed = true;
                    break;
                }
                j = (j + 1) & (SLOTS - 1);
            }
        }
        if !placed {
            t.lost += 1;
        } else {
            let b = hash(p) & (BLOOM_BITS - 1);
            BLOOM[b / 64].fetch_or(1 << (b % 64), Ordering::Relaxed);
        }
        unlock();
        let _ = BUSY.try_with(|b| b.set(false));
    }

    #[inline]
    pub fn on_free(p: *mut u8) {
        if INTERVAL.load(Ordering::Relaxed) == 0 {
            return;
        }
        let b = hash(p as usize) & (BLOOM_BITS - 1);
        if BLOOM[b / 64].load(Ordering::Relaxed) & (1 << (b % 64)) == 0 {
            return;
        }
        if BUSY.try_with(|b| b.get()) != Ok(false) {
            return;
        }
        forget(p as usize);
    }

    #[cold]
    #[inline(never)]
    fn forget(p: usize) {
        let me = thread_name();
        lock();
        // SAFETY: LOCK is held.
        let t = unsafe { &mut *T.0.get() };
        let mut j = hash(p) & (SLOTS - 1);
        for _ in 0..SLOTS {
            if t.ptr[j] == p {
                t.ptr[j] = TOMB;
                if t.tname[j] != me {
                    let (sid, owner, w) = (t.stack[j], t.tname[j], t.weight[j]);
                    let mut k = (sid as usize ^ owner[0] as usize ^ ((me[0] as usize) << 3)) % FOREIGN;
                    for _ in 0..FOREIGN {
                        let e = &mut t.foreign[k];
                        if e.4 == 0 || (e.0 == sid && e.1 == owner && e.2 == me) {
                            *e = (sid, owner, me, e.3 + w, e.4 + 1);
                            break;
                        }
                        k = (k + 1) % FOREIGN;
                    }
                }
                break;
            }
            if t.ptr[j] == 0 {
                break;
            }
            j = (j + 1) & (SLOTS - 1);
        }
        unlock();
    }

    fn t_foreign() -> Vec<(u32, [u8; 16], [u8; 16], usize, usize)> {
        lock();
        // SAFETY: LOCK is held.
        let t = unsafe { &*T.0.get() };
        let v = t.foreign.iter().filter(|e| e.4 != 0).copied().collect();
        unlock();
        v
    }

    fn t_stack(sid: u32) -> [usize; DEPTH] {
        lock();
        // SAFETY: LOCK is held.
        let r = unsafe { (*T.0.get()).stack_ips[sid as usize] };
        unlock();
        r
    }

    pub fn dump_samples(path: &str) -> bool {
        use std::io::Write;
        if INTERVAL.load(Ordering::Relaxed) == 0 {
            return false;
        }
        let _ = BUSY.try_with(|b| b.set(true));
        let nth = DUMPS.try_with(|d| { d.set(d.get() + 1); d.get() }).unwrap_or(0);
        let path = &format!("{path}.{nth}");
        // Aggregate per stack under the lock into a heap vector (this thread
        // does not sample while BUSY).
        let mut agg: std::collections::HashMap<(u32, [u8; 16]), (usize, usize)> = std::collections::HashMap::new();
        let mut ips_of: std::collections::HashMap<u32, [usize; DEPTH]> = std::collections::HashMap::new();
        let mut lost = 0;
        lock();
        // SAFETY: LOCK is held.
        let t = unsafe { &*T.0.get() };
        // The loop allocates (HashMap growth) while holding LOCK; other threads
        // only spin meanwhile, and this thread is BUSY, so it cannot deadlock.
        for j in 0..SLOTS {
            if t.ptr[j] > TOMB {
                let e = agg.entry((t.stack[j], t.tname[j])).or_insert((0, 0));
                e.0 += t.weight[j];
                e.1 += 1;
            }
        }
        for k in agg.keys() {
            ips_of.insert(k.0, t.stack_ips[k.0 as usize]);
        }
        lost += t.lost;
        unlock();
        let foreign: Vec<_> = t_foreign();
        let mut rows: Vec<_> = agg.into_iter().collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.1 .0));
        let mut out = String::new();
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
            let exe = std::env::current_exe().map(|p| p.display().to_string()).unwrap_or_default();
            if let Some(l) = maps.lines().find(|l| !exe.is_empty() && l.ends_with(&exe)) {
                out.push_str(&format!("#base {}\n", l.split('-').next().unwrap_or("")));
            }
        }
        #[cfg(target_os = "macos")]
        {
            extern "C" {
                fn _dyld_get_image_vmaddr_slide(i: u32) -> isize;
            }
            // SAFETY: dyld query for image 0 (the executable).
            out.push_str(&format!("#slide {:x}\n", unsafe { _dyld_get_image_vmaddr_slide(0) }));
        }
        out.push_str(&format!("#interval {} lost {}\n", INTERVAL.load(Ordering::Relaxed), lost));
        for ((sid, tn), (bytes, n)) in rows {
            let name: String = tn.iter().take_while(|c| **c != 0).map(|c| *c as char).map(|c| if c == ' ' { '_' } else { c }).collect();
            out.push_str(&format!("{bytes} {n} {}", if name.is_empty() { "-" } else { &name }));
            for ip in ips_of[&sid].iter().take_while(|x| **x != 0) {
                out.push_str(&format!(" {ip:x}"));
            }
            out.push('\n');
        }
        let nm = |n: &[u8; 16]| -> String { n.iter().take_while(|c| **c != 0).map(|c| if *c == b' ' { '_' } else { *c as char }).collect() };
        for (sid, a, f, w, n) in foreign {
            out.push_str(&format!("#foreign {w} {n} {}>{}", nm(&a), nm(&f)));
            for ip in t_stack(sid).iter().take_while(|x| **x != 0) {
                out.push_str(&format!(" {ip:x}"));
            }
            out.push('\n');
        }
        let ok = std::fs::File::create(path).and_then(|mut f| f.write_all(out.as_bytes())).is_ok();
        let _ = BUSY.try_with(|b| b.set(false));
        ok
    }
}

pub use imp::*;
