//! Golden test of the tiled layers: each run of a page's layer plan (fixed,
//! sticky, scrolling) rastered as a grid of 256 px tiles of premultiplied
//! ARGB must composite to the same pixels as the layer `PageLayer::fixed` /
//! `PageLayer::scrolling` paint in one piece, at the device scales the apps
//! use. Both are composited over one patterned canvas, so alpha is compared
//! and not only ink. `RH_LAYER_GOLDEN_TABLE=1` prints the table.

use rabbithole_engine::tile_golden::{compare_layers, LayerGoldenResult};
use rabbithole_engine::{Engine, Viewport};
use std::path::PathBuf;
use std::time::Duration;

const SCALES: [f32; 4] = [1.0, 1.5, 2.625, 3.0];

/// Bounded differences accepted one by one: page, kind, scale, most
/// differing pixels, largest channel delta, why. Everything else is identical.
const KNOWN_DIFFS: &[(&str, &str, f32, u64, u64, &str)] = &[
    ("fixed-transparency", "Fixed", 1.5, 6, 1, "one level in a strip right of the tile edge x=256, under a 30 px box-shadow blur, cause not found yet"),
    ("fixed-transparency", "Fixed", 2.625, 48, 1, "one level under the same box-shadow blur at scale 2.625, cause not found yet"),
];

fn files() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiles/layers");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).expect("fixtures").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "html")).collect();
    files.sort();
    files
}

fn line(name: &str, r: &LayerGoldenResult) -> String {
    format!("{name} {} scale {} {}x{}: ink {}/{} rows, {} px differ (max delta {}, bounds {:?})", r.kind, r.scale, r.width, r.height, r.ink.0, r.ink.1, r.diff.pixels, r.diff.max_delta, r.diff.bounds)
}

#[test]
fn tiled_layers_composite_like_the_page_layers() {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    engine.loader.load_scripts = false;
    let files = files();
    assert!(files.len() >= 5, "fixtures");
    let (mut table, mut failures, mut layers) = (Vec::new(), Vec::new(), 0usize);
    for file in &files {
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let url = format!("file://{}", file.to_string_lossy().replace('\\', "/"));
        let mut page = engine.load(&url, Viewport { width: 320.0, height: 400.0 }).expect("load");
        engine.settle_for_snapshot(&mut page, Duration::from_secs(2));
        for &scale in &SCALES {
            let Some(results) = compare_layers(&engine, &page, scale, 900.0, 256) else {
                failures.push(format!("{name}: no layer plan"));
                continue;
            };
            for r in results {
                layers += 1;
                let l = line(&name, &r);
                let known = KNOWN_DIFFS.iter().any(|&(n, k, s, px, d, _)| n == name && k == r.kind && s == scale && r.diff.pixels <= px && r.diff.max_delta as u64 <= d);
                if !r.identical() && !known {
                    failures.push(l.clone());
                }
                // A layer that has no ink in either path is not a test.
                if r.ink.0 == 0 || r.ink.1 == 0 {
                    failures.push(format!("{l}: empty layer"));
                }
                table.push(l);
            }
        }
    }
    if std::env::var_os("RH_LAYER_GOLDEN_TABLE").is_some() {
        for l in &table {
            eprintln!("{l}");
        }
    }
    assert!(layers >= files.len() * SCALES.len(), "every page has a layer at every scale: {layers}");
    assert!(failures.is_empty(), "tiled layers differ from the page layers:\n{}", failures.join("\n"));
}
