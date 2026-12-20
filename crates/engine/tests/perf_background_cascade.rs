//! Cascade cost of pages full of `background-*` and `box-shadow`
//! declarations (run by hand: `cargo test --test perf_background_cascade -- --ignored`).

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use std::time::Instant;

fn page(n: usize) -> String {
    let mut css = String::new();
    for i in 0..300 {
        css.push_str(&format!(
            ".c{i} {{ background: url(a{i}.png) 10px 20px / cover no-repeat padding-box content-box, linear-gradient(red, blue); box-shadow: 0 1px 2px rgba(0,0,0,.3), inset 0 0 1px red; }}\n\
             .d{i} {{ background-color: #fafafa; background-image: url(b{i}.png); background-size: 20px 30px; background-position: right 10px bottom 5px; background-repeat: repeat-x; background-clip: content-box; }}\n"
        ));
    }
    let mut body = String::new();
    for i in 0..n {
        body.push_str(&format!("<div class='c{} d{}' style='box-shadow: 1px 1px 2px red'>x</div>", i % 300, (i * 7) % 300));
    }
    format!("<!doctype html><style>{css}</style>{body}")
}

#[test]
#[ignore]
fn background_cascade_time() {
    let html = page(4000);
    let mut times = Vec::new();
    for _ in 0..5 {
        let mut e = Engine::new_bundled_fonts_only();
        let t = Instant::now();
        let _page = e.load_html(&html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
        times.push(t.elapsed().as_millis());
    }
    times.sort();
    assert_eq!(format!("PERF min {} median {} all {:?}", times[0], times[2], times), "");
}
