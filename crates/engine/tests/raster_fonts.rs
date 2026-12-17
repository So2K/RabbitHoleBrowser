//! Painting from the prepared, thread-safe fonts: the preparation covers
//! every text the painter draws on the engine's reftest fixtures and test
//! pages (no lookup misses), and the pixels are those of the page's own
//! `FontContext`.

use rabbithole_engine::layout::paint::{paint_items, prepare_raster_fonts};
use rabbithole_engine::{Engine, Viewport};
use rabbithole_gfx::Canvas;
use std::path::{Path, PathBuf};
use std::time::Duration;

fn html_files(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html")).collect()).unwrap_or_default();
    v.sort();
    v
}

#[test]
fn prepared_fonts_miss_nothing_on_the_fixtures_and_paint_the_same() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut files = html_files(&root.join("tests/fixtures/reftests"));
    files.extend(html_files(&root.join("../../tests/pages")));
    assert!(files.len() > 40);
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    engine.loader.load_scripts = false;
    let (mut texts, mut runs, mut total_misses, mut painted) = (0usize, 0usize, 0usize, 0usize);
    let mut failures = Vec::new();
    for f in &files {
        let url = format!("file://{}", f.to_string_lossy());
        let Ok(mut page) = engine.load(&url, Viewport { width: 800.0, height: 600.0 }) else { continue };
        engine.settle_for_snapshot(&mut page, Duration::from_millis(500));
        let items = &page.display_list.items;
        texts += items.iter().filter(|i| matches!(i, rabbithole_engine::layout::DisplayItem::Text { .. })).count();
        for scale in [1.0f32, 2.625] {
            let (w, h) = ((800.0 * scale) as u32, (600.0 * scale) as u32);
            let view = rabbithole_gfx::Rect::new(0.0, 0.0, w as f32, h as f32);
            let paint = |fonts: &dyn rabbithole_gfx::TextRaster| {
                let mut c = Canvas::new(w, h);
                c.clear(rabbithole_gfx::Color::WHITE);
                c.push_transform([scale, 0.0, 0.0, scale, 0.0, 0.0]);
                paint_items(items, &mut c, fonts, 0.0, 0.0, view, (0.0, 0.0));
                c.pop_transform();
                c
            };
            let reference = paint(&*page.fonts);
            let rf = prepare_raster_fonts(items, &page.fonts, 0.0, 0.0, view, (0.0, 0.0));
            let tile = paint(&rf);
            runs += rf.run_count();
            total_misses += rf.misses();
            painted += 1;
            if rf.misses() != 0 {
                failures.push(format!("{}: {} misses at scale {scale}", f.file_name().unwrap().to_string_lossy(), rf.misses()));
            }
            if reference.data != tile.data {
                failures.push(format!("{}: pixels differ at scale {scale}", f.file_name().unwrap().to_string_lossy()));
            }
        }
    }
    println!("RASTER_FONTS pages={} paints={painted} text_items={texts} shaped_runs={runs} misses={total_misses}", files.len());
    assert!(painted > 40 && texts > 100 && runs > 50);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Cost of the preparation against painting, on a long text page. Run with
/// `--ignored --nocapture`; prints numbers only.
#[test]
#[ignore]
fn measure_prepass_against_paint() {
    let words = ["office", "waffle", "fluent", "Layout", "paragraph", "texture", "quick", "brown", "fox", "jumps", "over", "lazy", "dog", "ffi", "AV", "Town", "reading", "column", "flow", "text"];
    let mut html = String::from("<html><body style='margin:0;width:760px;font:16px/1.4 sans-serif'>");
    for i in 0..700 {
        html.push_str("<p style='margin:8px;");
        if i % 7 == 0 {
            html.push_str("text-align:justify;");
        }
        if i % 11 == 0 {
            html.push_str("letter-spacing:1px;");
        }
        html.push_str("'>");
        for j in 0..40 {
            html.push_str(words[(i * 7 + j * 3) % words.len()]);
            html.push(' ');
            if j % 13 == 5 {
                html.push_str("<b>bold run</b> <i>italic run</i> ");
            }
        }
        html.push_str("</p>");
    }
    html.push_str("</body></html>");
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    let url = rabbithole_net::Url::parse("http://example.invalid/long.html").unwrap();
    let page = engine.load_html(&html, url, Viewport { width: 800.0, height: 600.0 });
    let items = &page.display_list.items;
    let scale = 2.625f32;
    let (w, h) = ((800.0 * scale) as u32, (600.0 * scale) as u32);
    let med = |mut v: Vec<f64>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    };
    let texts = items.iter().filter(|i| matches!(i, rabbithole_engine::layout::DisplayItem::Text { .. })).count();
    let mut paint_ms = Vec::new();
    let mut prepass_screen = Vec::new();
    let mut prepass_all = Vec::new();
    let mut raster_ms = Vec::new();
    let mut runs = 0;
    for _ in 0..7 {
        let view = rabbithole_gfx::Rect::new(0.0, 0.0, w as f32, h as f32);
        let t = std::time::Instant::now();
        let mut c = Canvas::new(w, h);
        c.clear(rabbithole_gfx::Color::WHITE);
        c.push_transform([scale, 0.0, 0.0, scale, 0.0, 0.0]);
        paint_items(items, &mut c, &*page.fonts, 0.0, 0.0, view, (0.0, 0.0));
        paint_ms.push(t.elapsed().as_secs_f64() * 1e3);
        let t = std::time::Instant::now();
        let rf = prepare_raster_fonts(items, &page.fonts, 0.0, 0.0, view, (0.0, 0.0));
        prepass_screen.push(t.elapsed().as_secs_f64() * 1e3);
        runs = rf.run_count();
        let t = std::time::Instant::now();
        let mut c = Canvas::new(w, h);
        c.clear(rabbithole_gfx::Color::WHITE);
        c.push_transform([scale, 0.0, 0.0, scale, 0.0, 0.0]);
        paint_items(items, &mut c, &rf, 0.0, 0.0, view, (0.0, 0.0));
        raster_ms.push(t.elapsed().as_secs_f64() * 1e3);
        let all = rabbithole_gfx::Rect::new(0.0, 0.0, w as f32, 1.0e7);
        let t = std::time::Instant::now();
        let _ = prepare_raster_fonts(items, &page.fonts, 0.0, 0.0, all, (0.0, 0.0));
        prepass_all.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let m = page.fonts.memory_detail();
    println!("PREPASS text_items={texts} screen_runs={runs} paint_ctx_ms={:.2} prepass_screen_ms={:.2} paint_raster_ms={:.2} prepass_whole_page_ms={:.2}", med(paint_ms), med(prepass_screen), med(raster_ms), med(prepass_all));
    println!("STORE glyphs={} glyph_bytes={}", m.glyph_count, m.glyph_bytes);
}
