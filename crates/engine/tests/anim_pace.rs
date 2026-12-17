//! `AnimationState::pace_ms` bounds how often CSS animations advance,
//! counted in style changes rather than judged by timing.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use std::time::{Duration, Instant};

const HTML: &str = "<!doctype html><style>@keyframes spin{from{width:10px}to{width:200px}}\
    #a{height:10px;background:#00f;animation:spin 10s linear infinite}</style><div id=a></div>";

/// Tick as fast as possible for `window`; count the ticks that changed styles.
fn advances(pace: f64, window: Duration) -> u32 {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = engine.load_html(HTML, Url::parse("https://example.test/").unwrap(), Viewport { width: 400.0, height: 300.0 });
    page.anim.pace_ms = pace;
    let start = Instant::now();
    let mut n = 0;
    while start.elapsed() < window {
        if engine.tick(&mut page).relayout { n += 1; }
        std::thread::sleep(Duration::from_millis(1));
    }
    n
}

#[test]
fn pace_bounds_the_number_of_animation_steps() {
    let window = Duration::from_millis(600);
    let free = advances(0.0, window);
    let paced = advances(100.0, window);
    // 100 ms of pace allows at most ~6 steps (plus the first) in 600 ms.
    assert!(paced <= 8, "paced steps {paced}");
    assert!(free > paced * 2, "free {free} vs paced {paced}");
}
