//! Style recalculation with container queries: 50 containers with 60
//! elements each, size and style queries, and a container resized in a loop.
//! Run on demand: `cargo test --release --test container_query_perf -- --ignored --nocapture`.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

#[test]
#[ignore]
fn container_query_style_recalculation_time() {
    let mut html = String::from(
        "<!doctype html><style>
        .c { container-type: inline-size; width: 300px; --x: 1; }
        .i { color: black; }
        @container (min-width: 200px) { .i { color: green; } }
        @container (min-width: 250px) and (max-width: 400px) { .i { margin: 1px; } }
        @container style(--x: 1) { .i { padding: 1px; } }
        @container style(--x: 2) { .i { padding: 2px; } }
        @container (width > 100px) { .i:nth-child(odd) { opacity: 0.9; } }
        </style>",
    );
    for _ in 0..50 {
        html.push_str("<div class=c>");
        for _ in 0..60 {
            html.push_str("<span class=i>x</span>");
        }
        html.push_str("</div>");
    }
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let t = std::time::Instant::now();
    let mut page = e.load_html(&html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    println!("load {:?}", t.elapsed());
    let js = "let n = 0; const cs = document.querySelectorAll('.c'); const t0 = performance.now(); for (let k = 0; k < 40; k++) { for (const c of cs) { c.style.width = (k % 2 ? 300 : 180) + 'px'; c.style.setProperty('--x', String(1 + k % 2)); } n += getComputedStyle(cs[0].firstChild).paddingTop.length; document.body.offsetHeight; } String(Math.round(performance.now() - t0))";
    let t = std::time::Instant::now();
    let ms = e.eval_in_page(&mut page, js);
    println!("resize loop: script {ms} ms, wall {:?}", t.elapsed());
}
