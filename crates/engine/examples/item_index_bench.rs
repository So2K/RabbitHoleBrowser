//! Display-list item index: build time and per-tile cost against the
//! linear walk, for a viewport of 1080x2340 device px at scale 2.625 cut
//! into 256x256 tiles.
//!
//! `item_index_bench synthetic <items>` : a flat synthetic article list
//! `item_index_bench html <paragraphs>` : a generated long HTML page laid out by the engine
//! `item_index_bench file <path.html>`  : a page file (scripts and images off)
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use rabbithole_gfx::{Canvas, Color, Family, FontContext, Rect};
use rabbithole_layout::{paint::{paint_items, paint_items_indexed}, DisplayItem as D, ItemIndex};
use std::time::{Duration, Instant};

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn synthetic(n: usize, fonts: &FontContext) -> Vec<D> {
    let font = fonts.select_bundled(Family::Sans, 400, false);
    let mut v = Vec::with_capacity(n);
    let mut y = 0.0f32;
    let mut k = 0usize;
    while v.len() < n {
        // One paragraph: a card with a shadow, a clip, a few lines, sometimes a rule.
        k += 1;
        let h = 24.0 * 5.0 + 16.0;
        if k % 3 == 0 {
            v.push(D::BoxShadow { rect: Rect::new(8.0, y, 395.0, h), radii: [(6.0, 6.0); 4], offset: (0.0, 2.0), blur: 8.0, spread: 0.0, color: Color::rgba(0, 0, 0, 60), inset: false });
        }
        v.push(D::Rect { rect: Rect::new(8.0, y, 395.0, h), color: Color::rgb(250, 250, 250), radius: 6.0 });
        v.push(D::PushClip(Rect::new(8.0, y, 395.0, h)));
        for l in 0..5 {
            v.push(D::Text { x: 16.0, y: y + 24.0 * (l + 1) as f32, font, size: 16.0, color: Color::rgb(20, 20, 20), text: format!("Line {l} of paragraph {k}: the quick brown fox jumps over the lazy dog"), letter_spacing: 0.0, word_spacing: 0.0, shadows: Box::default(), stroke: None, small_caps: false, oblique: false });
        }
        v.push(D::PopClip);
        if k % 4 == 0 {
            v.push(D::Line { x0: 8.0, y0: y + h + 4.0, x1: 403.0, y1: y + h + 4.0, width: 1.0, color: Color::rgb(200, 200, 200), style: rabbithole_style::TextDecorationStyle::Solid });
        }
        y += h + 12.0;
    }
    v
}

fn long_html(paragraphs: usize) -> String {
    let mut s = String::from("<!doctype html><meta name=viewport content='width=device-width'><style>body{margin:8px;font:16px/1.5 sans-serif}article{padding:12px;margin:12px 0;border-radius:8px;box-shadow:0 2px 8px rgba(0,0,0,.25);background:#fafafa}h2{margin:0 0 6px}p{margin:0 0 8px}a{color:#05c}.c{overflow:hidden;border:1px solid #ccc;padding:4px}</style>");
    for i in 0..paragraphs {
        s.push_str(&format!("<article><h2>Article {i}</h2><p>The quick brown fox jumps over the lazy dog. <a href=#>A link {i}</a> and <b>bold</b> text, with <i>italic words</i> that make the paragraph long enough to wrap over several lines of a phone-width viewport.</p><div class=c><p>Nested box {i} with a clipped overflow and more text to paint in it.</p></div></article>"));
    }
    s
}

fn bench(label: &str, items: &[D], sticky: &[usize], fonts: &FontContext, doc_h: f32) {
    let scale = 2.625f32;
    let t = Instant::now();
    let reps = 5;
    let mut ix = ItemIndex::build_items(items, sticky);
    for _ in 1..reps {
        ix = ItemIndex::build_items(items, sticky);
    }
    let build = ms(t.elapsed()) / reps as f64;
    let st = ix.stats();
    println!("== {label}: {} items, doc height {doc_h:.0} css px; index: {} units, {} infinite, {} fixed, {} tall, {} buckets / {} entries; build {build:.3} ms", st.items, st.units, st.infinite, st.fixed, st.tall, st.buckets, st.bucket_entries);
    for (name, frac) in [("top", 0.0f32), ("middle", 0.5), ("bottom", 1.0)] {
        let scroll_y = ((doc_h - 2340.0 / scale) * frac).max(0.0).floor();
        let (mut lin_total, mut idx_total, mut query_total) = (0.0f64, 0.0f64, 0.0f64);
        let mut tiles = 0;
        let mut per_tile: Vec<(f64, f64)> = Vec::new();
        for ty in (0..2340).step_by(256) {
            for tx in (0..1080).step_by(256) {
                let view = Rect::new(tx as f32 / scale - 2.0, ty as f32 / scale - 2.0, 256.0 / scale + 4.0, 256.0 / scale + 4.0);
                let run = |indexed: bool| {
                    let mut best = f64::MAX;
                    let mut data = Vec::new();
                    for _ in 0..3 {
                        let mut cv = Canvas::new(256, 256);
                        cv.clear(Color::WHITE);
                        cv.push_transform([scale, 0.0, 0.0, scale, -(tx as f32), -(ty as f32)]);
                        let t = Instant::now();
                        if indexed {
                            paint_items_indexed(&ix, items, &mut cv, fonts, 0.0, scroll_y, view, (0.0, 0.0));
                        } else {
                            paint_items(items, &mut cv, fonts, 0.0, scroll_y, view, (0.0, 0.0));
                        }
                        best = best.min(ms(t.elapsed()));
                        data = cv.data;
                    }
                    (best, data)
                };
                let (lin, a) = run(false);
                let (idx, b) = run(true);
                assert!(a == b, "{label} {name}: tile ({tx},{ty}) differs");
                let mut q = f64::MAX;
                for _ in 0..5 {
                    let t = Instant::now();
                    let r = ix.query(view, (0.0, scroll_y), (0.0, 0.0));
                    std::hint::black_box(&r);
                    q = q.min(ms(t.elapsed()));
                }
                lin_total += lin;
                idx_total += idx;
                query_total += q;
                per_tile.push((lin, idx));
                tiles += 1;
            }
        }
        per_tile.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
        let med = per_tile[per_tile.len() / 2];
        println!("  scroll {name:6} ({scroll_y:>8.0}): {tiles} tiles; linear {lin_total:8.3} ms total, indexed {idx_total:8.3} ms total (query alone {query_total:.4} ms); median tile linear {:.3} indexed {:.3}", med.0, med.1);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("synthetic");
    let arg = args.get(1).cloned().unwrap_or_default();
    match mode {
        "synthetic" => {
            let n: usize = arg.parse().unwrap_or(20000);
            let fonts = FontContext::new();
            let items = synthetic(n, &fonts);
            let h = items.iter().filter_map(|i| if let D::Text { y, .. } = i { Some(*y) } else { None }).fold(0.0f32, f32::max);
            bench("synthetic", &items, &[], &fonts, h);
        }
        _ => {
            let html = if mode == "html" { long_html(arg.parse().unwrap_or(2000)) } else { std::fs::read_to_string(&arg).expect("read page") };
            let mut engine = Engine::new_bundled_fonts_only();
            engine.scripting = false;
            engine.loader.load_scripts = false;
            engine.loader.load_images = false;
            let t = Instant::now();
            let page = engine.load_html(&html, Url::parse("https://example.test/").unwrap(), Viewport { width: 1080.0 / 2.625, height: 2340.0 / 2.625 });
            println!("page loaded in {:.0} ms", ms(t.elapsed()));
            let sticky: Vec<usize> = page.display_list.sticky.iter().map(|p| p.item).collect();
            bench(&format!("{mode} {arg}"), &page.display_list.items, &sticky, &page.fonts, page.layout.height);
        }
    }
}
