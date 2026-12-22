//! The pool-return policy of the size-class allocator, in a process of its own:
//! these tests leave scattered free blocks in the shared pool, which the unit
//! tests of the reclaim (they expect freshly carved chunks) must not inherit.
#![cfg(any(target_os = "linux", target_os = "android", windows))]

use rabbithole_js::alloc::{self, RhAlloc};
use std::alloc::{GlobalAlloc, Layout};

#[global_allocator]
static A: RhAlloc = RhAlloc;

/// The tests share the pool and the policy's globals.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

const PAGE: usize = 4096;

/// A thread's cached free blocks reach the pool (where another thread's
/// reclaim sees them) when a flush was requested and it answers.
#[test]
fn flush_request_moves_cached_blocks_to_the_pool() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let layout = Layout::from_size_align(64, 8).unwrap();
    let (tx, rx) = std::sync::mpsc::channel::<()>();
    let (back_tx, back_rx) = std::sync::mpsc::channel::<()>();
    let owner = std::thread::spawn(move || unsafe {
        let a = RhAlloc;
        alloc::enable_for_this_thread();
        let blocks: Vec<usize> = (0..40_000).map(|_| a.alloc(layout) as usize).collect();
        for p in blocks {
            a.dealloc(p as *mut u8, layout);
        }
        back_tx.send(()).unwrap();
        // Idle: wait for the request, then answer it.
        rx.recv().unwrap();
        alloc::flush_if_requested();
        back_tx.send(()).unwrap();
        rx.recv().unwrap();
    });
    back_rx.recv().unwrap();
    // Free bytes the pool holds, counting what a reclaim returned meanwhile.
    let seen = || {
        let st = alloc::reclaim_stats();
        st.pool_free + st.decommitted_pages * PAGE + st.released_chunks * (1 << 18)
    };
    // A first pass returns what can go, so the second one finds little to remove.
    std::thread::spawn(seen).join().unwrap();
    // The owner's cache holds the blocks: a reclaim on another thread does not see them.
    let before = std::thread::spawn(seen).join().unwrap();
    alloc::request_flush();
    tx.send(()).unwrap();
    back_rx.recv().unwrap();
    let after = std::thread::spawn(seen).join().unwrap();
    tx.send(()).unwrap();
    owner.join().unwrap();
    assert!(after >= before + 30_000 * 64, "pool saw {before} -> {after}");
}

/// The policy starts a round after live bytes fell, not before, not twice
/// in a row; the round returns pages and keeps what lives.
#[test]
fn pool_return_tick_starts_after_a_fall_and_is_rate_limited() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let layout = Layout::from_size_align(400, 8).unwrap();
    let (st, quiet, second, kept_ok) = std::thread::spawn(move || unsafe {
        let a = RhAlloc;
        alloc::enable_for_this_thread();
        alloc::flush_if_requested();
        // Other tests left free blocks in the pool (a round may be due for them): let that round
        // run and its 2 s spacing pass, so what follows is about this test's own fall.
        let (ptx, prx) = std::sync::mpsc::channel();
        if alloc::pool_return_tick(move |_, _| drop(ptx.send(()))) {
            prx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(2100));
        // 75 000 blocks of 400 bytes (~30 MB), one in 400 lives on.
        let blocks: Vec<usize> = (0..75_000).map(|_| a.alloc(layout) as usize).collect();
        for (i, p) in blocks.iter().enumerate() {
            std::ptr::write_bytes(*p as *mut u8, (i % 200) as u8 + 1, 400);
        }
        let quiet = alloc::pool_return_tick(|_, _| {}); // records the high mark only
        let mut kept = Vec::new();
        for (i, p) in blocks.into_iter().enumerate() {
            if i % 400 == 0 {
                kept.push((i, p));
            } else {
                a.dealloc(p as *mut u8, layout);
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let started = alloc::pool_return_tick(move |st, _| tx.send(st).unwrap());
        assert!(started, "a 30 MB fall must start a round");
        let second = alloc::pool_return_tick(|_, _| {});
        let st = rx.recv_timeout(std::time::Duration::from_secs(30)).unwrap();
        let kept_ok = kept.iter().all(|(i, p)| *(*p as *const u8) == (i % 200) as u8 + 1 && *((*p + 399) as *const u8) == (i % 200) as u8 + 1);
        for (_, p) in kept {
            a.dealloc(p as *mut u8, layout);
        }
        (st, quiet, second, kept_ok)
    })
    .join()
    .unwrap();
    assert!(!quiet, "nothing fell yet");
    assert!(!second, "rounds are at least 2 s apart");
    assert!(kept_ok, "live blocks are intact");
    assert!(st.decommitted_pages >= 16 || st.released_chunks >= 1, "{st:?}");
    assert!(alloc::pool_return_rounds() >= 1);
}
