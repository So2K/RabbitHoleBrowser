//! The heap a parsed style sheet keeps. Page sheets run to megabytes of CSS
//! and a phone holds one per tab, so selector and declaration layout matters:
//! this test fails when the retained size per rule grows back.
//!
//! One test per binary: the counting allocator sees every thread.
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

static LIVE: AtomicIsize = AtomicIsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

/// A sheet shaped like a framework / site bundle: few distinct class names
/// repeated in many selectors, short declaration blocks.
fn sheet(rules: usize) -> String {
    let mut s = String::new();
    for i in 0..rules {
        let (a, b, c) = (i % 97, i % 31, i % 13);
        s += &format!(".block-{a} .item-{b} > a.link-{c}:hover, .block-{a}.active .item-{b} li {{ color: #{:06x}; margin: 0 auto; padding: {}px {}px }}\n", i * 2654435 % 0xffffff, i % 9, i % 5);
        if i % 4 == 0 {
            s += &format!("@media (min-width: 600px) {{ .block-{a} .item-{b}:not(.hidden-{c}) {{ display: none }} }}\n");
        }
    }
    s
}

#[test]
fn parsed_sheet_keeps_little_memory() {
    let css = sheet(4000);
    let before = LIVE.load(Ordering::Relaxed);
    let parsed = rabbithole_css::parse_stylesheet(&css);
    let kept = LIVE.load(Ordering::Relaxed) - before;
    assert!(!parsed.rules.is_empty());
    eprintln!("source={} kept={kept} per_rule={}", css.len(), kept / 5000);
    assert!(kept < BOUND, "a parsed sheet of {} source bytes keeps {kept} bytes (bound {BOUND})", css.len());
}

// Parsed before the compact names: 9.43 MB; after: 7.93 MB.
const BOUND: isize = 8_300_000;
