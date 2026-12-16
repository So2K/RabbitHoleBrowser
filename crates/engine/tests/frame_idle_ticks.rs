//! Idle frames are not ticked because their top document has mail to route:
//! a frame that writes `localStorage` (a storage notice for the other
//! documents) wakes only itself, not every iframe on every write.

use rabbithole_engine::net::Url;
use rabbithole_engine::scripting::TICK_CALLS;
use rabbithole_engine::{Engine, Viewport};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

#[test]
fn storage_writes_of_the_top_page_do_not_tick_idle_frames() {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    // Frame 0 writes localStorage every 50 ms (a notice for the other frames);
    // frames 1..5 are idle.
    let writer = "<iframe srcdoc=\"<script>setInterval(function(){ localStorage.setItem('k', String(Math.random())); }, 50);</script>\"></iframe>";
    let idle: String = (1..6).map(|i| format!("<iframe srcdoc=\"<p>idle frame {i}</p>\"></iframe>")).collect();
    let html = format!("<!doctype html>{writer}{idle}");
    let mut p = e.load_html(&html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    // Let the frames load.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(600) {
        e.tick(&mut p);
        std::thread::sleep(Duration::from_millis(2));
    }
    // Then tick only when the page says it is due, for two seconds.
    let (mut top_ticks, before) = (0u64, TICK_CALLS.load(Ordering::Relaxed));
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(2000) {
        let now = e.start.elapsed().as_secs_f64() * 1000.0;
        match p.next_script_due() {
            Some(due) if due <= now + 0.5 => {
                e.tick(&mut p);
                top_ticks += 1;
            }
            _ => std::thread::sleep(Duration::from_millis(1)),
        }
    }
    let all = TICK_CALLS.load(Ordering::Relaxed) - before;
    // The writer ticks once per top tick. A pending notice used to wake the
    // five idle frames too (about 40 notices in two seconds, so about 200
    // extra ticks); now they do not tick at all.
    let extra = all.saturating_sub(top_ticks * 2);
    assert!(top_ticks >= 20, "the writer's 50 ms timer keeps the top page running: {top_ticks}");
    assert!(extra < 100, "{extra} ticks of idle frames ({all} in all for {top_ticks} top ticks, 1 writer, 5 idle frames)");
}
