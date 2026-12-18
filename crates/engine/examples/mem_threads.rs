//! Per-document memory of several documents in one process, each on a
//! thread of its own (how a renderer process hosts same-site embeds):
//! `cargo run --release -p rabbithole-engine --example mem_threads -- <file.html> <N> [--wait-ms N]`

use rabbithole_engine::script::js::alloc::{self, RhAlloc};
use rabbithole_engine::{Engine, Viewport};
use rabbithole_engine::net::Url;
use std::alloc::{GlobalAlloc, Layout};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::{Duration, Instant};

static LIVE: AtomicIsize = AtomicIsize::new(0);

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        RhAlloc.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        RhAlloc.dealloc(p, l)
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        RhAlloc.alloc_zeroed(l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        RhAlloc.realloc(p, l, n)
    }
}

#[global_allocator]
static A: Counting = Counting;

fn rss_kb() -> usize {
    if let Ok(s) = std::fs::read_to_string("/proc/self/status") {
        for l in s.lines() {
            if let Some(v) = l.strip_prefix("VmRSS:") {
                return v.trim().trim_end_matches("kB").trim().parse().unwrap_or(0);
            }
        }
    }
    std::process::Command::new("ps").args(["-o", "rss=", "-p", &std::process::id().to_string()]).output().ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse().ok()).unwrap_or(0)
}

fn mb(b: isize) -> String {
    format!("{:.1} MB", b as f64 / 1048576.0)
}

fn state(tag: &str) {
    println!("[{tag}] counted_live={} thread_bytes={} rss={:.1} MB", mb(LIVE.load(Ordering::Relaxed)), mb(alloc::thread_bytes_in_use()), rss_kb() as f64 / 1024.0);
}


fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (Some(path), Some(n)) = (args.get(1), args.get(2).and_then(|v| v.parse::<usize>().ok())) else {
        eprintln!("usage: mem_threads <file.html> <N> [--wait-ms N]");
        std::process::exit(2);
    };
    let wait: u64 = args.iter().position(|a| a == "--wait-ms").and_then(|i| args.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(1500);
    let html = std::sync::Arc::new(std::fs::read_to_string(path).expect("read html"));
    state("start");
    let loaded = std::sync::Arc::new(std::sync::Barrier::new(n + 1));
    let release = std::sync::Arc::new(std::sync::Barrier::new(n + 1));
    let mut handles = Vec::new();
    for _ in 0..n {
        let (html, loaded, release) = (html.clone(), loaded.clone(), release.clone());
        handles.push(std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
            alloc::enable_for_this_thread();
            let mut engine = Engine::new();
            engine.loader.load_fonts = false;
            engine.loader.load_images = false;
            let vp = Viewport { width: 400.0, height: 300.0 };
            let mut page = engine.load_html(&html, Url::parse("https://example.test/").unwrap(), vp);
            let deadline = Instant::now() + Duration::from_millis(wait);
            while Instant::now() < deadline {
                match page.next_script_due() {
                    Some(due) => {
                        let now = engine.start.elapsed().as_secs_f64() * 1000.0;
                        if due > now {
                            std::thread::sleep(Duration::from_micros(((due - now) * 1000.0) as u64).min(Duration::from_millis(20)));
                        }
                        engine.tick(&mut page);
                    }
                    None => break,
                }
            }
            page.collect_garbage();
            if std::env::var_os("MEM_THREADS_RECLAIM").is_some() {
                let st = alloc::reclaim_stats();
                println!("reclaim: {st:?}");
            }
            let census = page.memory_census();
            let js_total: usize = census.js.iter().map(|(_, c)| c.accounted()).sum();
            println!("doc: thread_bytes={} accounted js={} non_js={}", mb(alloc::thread_bytes_in_use()), mb(js_total as isize), mb(census.non_js_bytes() as isize));
            if std::env::var_os("MEM_THREADS_CENSUS").is_some() {
                for l in census.lines() {
                    println!("{l}");
                }
            }
            loaded.wait();
            release.wait();
            drop(page);
        }).expect("spawn"));
    }
    loaded.wait();
    state(&format!("{n}_docs_alive"));
    release.wait();
    for h in handles {
        let _ = h.join();
    }
    state("after_drop");
}
