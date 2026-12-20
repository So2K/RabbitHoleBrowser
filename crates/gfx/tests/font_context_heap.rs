//! Creating a FontContext must not copy the bundled font data to the heap.

use rabbithole_gfx::FontContext;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Counting;
static LIVE: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size(), Ordering::Relaxed);
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n, Ordering::Relaxed);
        LIVE.fetch_sub(l.size(), Ordering::Relaxed);
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static A: Counting = Counting;

#[test]
fn a_font_context_does_not_copy_the_bundled_fonts() {
    let _warm = FontContext::new();
    let before = LIVE.load(Ordering::Relaxed);
    let n = 8;
    let held: Vec<FontContext> = (0..n).map(|_| FontContext::new()).collect();
    let per = (LIVE.load(Ordering::Relaxed) - before) / n;
    println!("heap bytes per FontContext: {per}");
    drop(held);
    assert!(per < 500_000, "a FontContext holds {per} heap bytes");
}
