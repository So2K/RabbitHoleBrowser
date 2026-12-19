//! Wall time of rastering the tiles of one screen (1080x2340 device px at
//! scale 2.625, 256 px tiles) one after the other on this thread against the
//! raster pool with 0, 1, 2, 4 and 6 threads.
//!
//! `pool_bench html <paragraphs> [scroll_fraction]` a generated long page
//! `pool_bench file <path.html> [scroll_fraction]`  a page file (scripts and images off)
//! `RH_POOL_BENCH_RUNS` runs per row (default 9); the median is printed.
use rabbithole_engine::layout::paint::parallel::{raster_tiles, TileJob, TileSource};
use rabbithole_engine::layout::paint::pool::{Priority, RasterPool};
use rabbithole_engine::layout::paint::{prepare_raster_fonts, raster_tile_indexed, TileRect, TileView};
use rabbithole_engine::layout::ItemIndex;
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use rabbithole_gfx::Rect;
use std::time::Instant;

fn long_html(paragraphs: usize) -> String {
    let mut s = String::from("<!doctype html><meta name=viewport content='width=device-width'><style>body{margin:8px;font:16px/1.5 sans-serif}article{padding:12px;margin:12px 0;border-radius:8px;box-shadow:0 2px 8px rgba(0,0,0,.25);background:#fafafa}h2{margin:0 0 6px}p{margin:0 0 8px}a{color:#05c}.c{overflow:hidden;border:1px solid #ccc;padding:4px;background:linear-gradient(#fff,#eef)}</style>");
    for i in 0..paragraphs {
        s.push_str(&format!("<article><h2>Article {i}</h2><p>The quick brown fox jumps over the lazy dog. <a href=#>A link {i}</a> and <b>bold</b> text, with <i>italic words</i> that make the paragraph long enough to wrap over several lines of a phone-width viewport.</p><div class=c><p>Nested box {i} with a clipped overflow and more text to paint in it.</p></div></article>"));
    }
    s
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("html");
    let arg = args.get(1).cloned().unwrap_or_default();
    let frac: f32 = args.get(2).and_then(|v| v.parse().ok()).unwrap_or(0.5);
    let runs: usize = std::env::var("RH_POOL_BENCH_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(9);
    let html = if mode == "html" { long_html(arg.parse().unwrap_or(1500)) } else { std::fs::read_to_string(&arg).expect("read page") };
    let scale = 2.625f32;
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    engine.loader.load_scripts = false;
    engine.loader.load_images = false;
    let page = engine.load_html(&html, Url::parse("https://example.test/").unwrap(), Viewport { width: 1080.0 / scale, height: 2340.0 / scale });
    let items = &page.display_list.items;
    let index = ItemIndex::build(&page.display_list);
    let scroll_y = ((page.layout.height - 2340.0 / scale) * frac).max(0.0).floor();
    let view = TileView { scale, scroll: (0.0, scroll_y), fixed_origin: (0.0, 0.0), background: page.background, layer_shift: None };
    let mut jobs = Vec::new();
    for ty in (0..2340).step_by(256) {
        for tx in (0..1080).step_by(256) {
            jobs.push(TileJob { rect: TileRect::new(tx, ty, 256.min(1080 - tx) as u32, 256.min(2340 - ty) as u32), priority: Priority::Visible });
        }
    }
    println!("# {mode} {arg}: {} items, doc {:.0} css px, scroll {scroll_y}, {} tiles, scale {scale}, cores {}", items.len(), page.layout.height, jobs.len(), std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0));

    let seq: Vec<f64> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            for j in &jobs {
                std::hint::black_box(raster_tile_indexed(items, &index, j.rect, &view, &*page.fonts));
            }
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let seq_ms = median(seq);
    println!("sequential (tab thread, FontContext)  {seq_ms:8.2} ms");
    let area = Rect::new(0.0, scroll_y - 2.0, 1080.0 / scale + 4.0, 2340.0 / scale + 4.0);
    let prep: Vec<f64> = (0..runs)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(prepare_raster_fonts(items, &page.fonts, 0.0, scroll_y, area, (0.0, 0.0)));
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    println!("font prepass alone                    {:8.2} ms", median(prep));
    let src = TileSource { items, index: Some(&index), view, fast: None };
    for threads in [0usize, 1, 2, 4, 6] {
        let pool = RasterPool::new(threads);
        let ms: Vec<f64> = (0..runs)
            .map(|_| {
                let t = Instant::now();
                let (done, report) = raster_tiles(&pool, &src, &page.fonts, &jobs);
                let e = t.elapsed().as_secs_f64() * 1e3;
                assert_eq!((report.misses, report.failed), (0, 0));
                std::hint::black_box(done);
                e
            })
            .collect();
        let m = median(ms);
        println!("pool {threads} threads (+caller), prepass included {m:8.2} ms  speedup {:.2}x", seq_ms / m);
    }
}
