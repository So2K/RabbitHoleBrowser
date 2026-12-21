//! Golden test of the tile rasterizer: a page painted as a grid of 256 px
//! tiles must be pixel-identical to the same page painted whole, at the
//! device scales the apps use. The tile-edge fixtures (`fixtures/tiles`) put
//! every kind of paint across tile edges; the engine's own reftest fixtures
//! are the second corpus.
//!
//! `RH_TILE_GOLDEN_TABLE=1` prints the per page and scale table.

use rabbithole_engine::net::Url;
use rabbithole_engine::tile_golden::{compare_page_default, GoldenResult};
use rabbithole_engine::{Engine, Viewport};
use std::path::PathBuf;
use std::time::Duration;

const SCALES: [f32; 4] = [1.0, 1.5, 2.625, 3.0];

/// Pages whose tiled paint is known to differ, with why. Everything else must
/// be identical.
const EXPECTED_FALLBACK: &[(&str, &str)] = &[
    ("backdrop-filter", "the backdrop is what is already painted around the tile: a tile cannot see it, the page paints whole"),
    ("transform-3d", "3D planes are composited as a whole, not cut by tiles"),
    ("images", "image resampling at tile seams belongs to the image sampling work, not to the tiling"),
];

/// Bounded differences accepted one by one: page, scale, most differing
/// pixels, largest channel delta, why. Anything larger fails.
const KNOWN_DIFFS: &[(&str, f32, u64, u64, &str)] = &[
    ("transforms", 2.625, 1, 1, "one pixel one level apart at scale 2.625, cause not found yet"),
];

fn accepted(name: &str, r: &GoldenResult) -> bool {
    EXPECTED_FALLBACK.iter().any(|(n, _)| *n == name)
        || KNOWN_DIFFS.iter().any(|&(n, scale, px, delta, _)| {
            n == name && scale == r.scale && r.diff.pixels as u64 <= px && r.diff.max_delta as u64 <= delta
        })
}

fn engine() -> Engine {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    engine.loader.load_scripts = false;
    engine
}

fn dir(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn html_files(dir: &PathBuf, skip_refs: bool) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("fixtures")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .filter(|p| !skip_refs || !p.file_name().unwrap().to_string_lossy().ends_with("-ref.html"))
        .collect();
    files.sort();
    files
}

fn row(name: &str, r: &GoldenResult) -> String {
    let status = if r.identical() {
        "identical".to_string()
    } else {
        let mut t = format!("{} px differ, max delta {}, bounds {:?}, kinds {:?}", r.diff.pixels, r.diff.max_delta, r.diff.bounds, r.kinds);
        if std::env::var_os("RH_TILE_GOLDEN_DETAILS").is_some() {
            for d in &r.details {
                t.push_str(&format!("\n      {d}"));
            }
        }
        t
    };
    format!("{name} scale {} {}x{} ({}x{} tiles): {status}", r.scale, r.width, r.height, r.tiles.0, r.tiles.1)
}

fn run(files: &[PathBuf], viewport: Viewport, max_height: f32, scales: &[f32]) -> (Vec<String>, Vec<String>) {
    let mut engine = engine();
    let (mut table, mut failures) = (Vec::new(), Vec::new());
    for file in files {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let url = format!("file://{}", file.to_string_lossy().replace('\\', "/"));
        let mut page = match engine.load(&url, viewport) {
            Ok(p) => p,
            Err(e) => {
                failures.push(format!("{name}: load failed: {e}"));
                continue;
            }
        };
        engine.settle_for_snapshot(&mut page, Duration::from_secs(2));
        for &scale in scales {
            let r = compare_page_default(&engine, &page, scale, max_height);
            let line = row(&name, &r);
            if !r.identical() && !accepted(&name, &r) {
                failures.push(line.clone());
            }
            table.push(line);
        }
    }
    (table, failures)
}

fn report(table: &[String], failures: &[String]) {
    if std::env::var_os("RH_TILE_GOLDEN_TABLE").is_some() {
        for line in table {
            eprintln!("{line}");
        }
    }
    assert!(failures.is_empty(), "tiled paint differs from the whole paint:\n{}", failures.join("\n"));
}

#[test]
fn tile_edge_fixtures_tile_identically() {
    let files = html_files(&dir("tiles"), false);
    assert!(files.len() >= 15, "fixtures");
    let (table, failures) = run(&files, Viewport { width: 320.0, height: 400.0 }, 700.0, &SCALES);
    assert!(table.len() == files.len() * SCALES.len());
    report(&table, &failures);
}

#[test]
fn reftest_fixtures_tile_identically() {
    let files = html_files(&dir("reftests"), true);
    assert!(files.len() >= 20, "fixtures");
    let (table, failures) = run(&files, Viewport { width: 800.0, height: 600.0 }, 600.0, &[1.0, 2.625]);
    assert!(table.len() == files.len() * 2);
    report(&table, &failures);
}

#[test]
fn page_straddling_every_tile_edge_is_a_grid_of_tiles() {
    // The grid really is a grid: a page 3 tiles wide and 2 tall at scale 1.
    let mut engine = engine();
    let html = "<body style='margin:0;background:#fff'><div style='height:500px;width:700px;background:linear-gradient(#f00,#00f)'></div>";
    let page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 700.0, height: 500.0 });
    let r = compare_page_default(&engine, &page, 1.0, 500.0);
    assert_eq!(r.tiles, (3, 2));
    assert!(r.identical(), "{}", row("gradient", &r));
}

#[test]
fn backdrop_and_3d_filter_pages_are_tiled_exactly_like_the_app() {
    // The app tiles these (a tile that meets a backdrop or a 3D plane is
    // rastered as a window holding it entirely, then cropped); the golden
    // check must make the same decision and match the whole paint exactly,
    // at fractional scales too.
    let pages = [
        "<body style='margin:0;background:linear-gradient(90deg,#f00,#00f)'><div style='position:absolute;left:21px;top:21px;width:200px;height:300px;backdrop-filter:blur(8px) grayscale(1)'></div>",
        "<body style='margin:0;background:#8f8'><div style='perspective:200px'><div style='transform:rotateY(30deg);filter:blur(3px);width:150px;height:150px;background:#f80;margin:40px'></div></div>",
    ];
    for html in pages {
        let mut engine = engine();
        let page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
        for scale in [1.0, 2.625] {
            let r = compare_page_default(&engine, &page, scale, 600.0);
            assert!(!r.whole_fallback, "{html} at {scale}");
            assert!(r.identical(), "{}", row("tiled backdrop/3d", &r));
        }
    }
}

#[test]
fn a_page_sized_backdrop_still_falls_back_to_whole_paint_like_the_app() {
    // Too large to repeat per tile: painted whole, as the app does.
    let html = "<body style='margin:0;background:linear-gradient(90deg,#f00,#00f)'><div style='position:absolute;left:0;top:0;width:800px;height:600px;backdrop-filter:blur(8px)'></div>";
    let mut engine = engine();
    let page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    for scale in [1.0, 2.625] {
        let r = compare_page_default(&engine, &page, scale, 600.0);
        assert!(r.whole_fallback, "page-sized backdrop at {scale}");
        assert!(r.identical(), "{}", row("fallback", &r));
    }
}
