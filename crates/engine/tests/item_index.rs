//! Tiles painted through the display-list item index equal tiles painted
//! by the linear walk, on the reftest fixtures and the sample pages.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use rabbithole_gfx::{Canvas, Rect};
use rabbithole_layout::{paint::{paint_items, paint_items_indexed}, ItemIndex};
use std::path::PathBuf;

struct Rng(u64);
impl Rng {
    fn n(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n.max(1)
    }
}

fn pages() -> Vec<PathBuf> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut v: Vec<PathBuf> = std::fs::read_dir(root.join("tests/fixtures/reftests"))
        .expect("fixtures")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "html"))
        .collect();
    for name in ["light.html", "kitchen-sink.html", "heavy-app.html"] {
        v.push(root.join("../../tests/pages").join(name));
    }
    v.sort();
    v
}

#[test]
fn indexed_tiles_equal_linear_tiles_on_fixtures() {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    engine.loader.load_scripts = false;
    engine.loader.load_images = false;
    let (mut pages_done, mut tiles_done, mut skipped_units) = (0, 0u64, 0usize);
    for path in pages() {
        let html = std::fs::read_to_string(&path).unwrap();
        let url = Url::parse("https://example.test/").unwrap();
        let page = engine.load_html(&html, url, Viewport { width: 800.0, height: 600.0 });
        let list = &page.display_list;
        let sticky: Vec<usize> = list.sticky.iter().map(|p| p.item).collect();
        let ix = ItemIndex::build(list);
        assert_eq!(ix.len(), list.items.len());
        let doc = (page.layout.width.max(800.0), page.layout.height.max(600.0).min(6000.0));
        let mut r = Rng(path.to_string_lossy().len() as u64 * 2654435761 + 1);
        for scale in [1.0f32, 2.625] {
            for t in 0..14 {
                let size = if t % 2 == 0 { (256u32, 256u32) } else { (100 + r.n(150) as u32, 100 + r.n(150) as u32) };
                // The first tiles sit at the top and bottom of the page.
                let tile = match t {
                    0 => (0, 0),
                    1 => (0, ((doc.1 * scale) as i32 - 256).max(0)),
                    _ => (r.n((doc.0 * scale) as u64) as i32, r.n((doc.1 * scale) as u64) as i32),
                };
                let scroll = if t % 3 == 2 { (0.0, r.n(500) as f32) } else { (0.0, 0.0) };
                let fixed_origin = (0.0, 0.0);
                let view = Rect::new(tile.0 as f32 / scale - 2.0, tile.1 as f32 / scale - 2.0, size.0 as f32 / scale + 4.0, size.1 as f32 / scale + 4.0);
                let raster = |indexed: bool| {
                    let mut cv = Canvas::new(size.0, size.1);
                    cv.clear(rabbithole_gfx::Color::WHITE);
                    cv.push_transform([scale, 0.0, 0.0, scale, -(tile.0 as f32), -(tile.1 as f32)]);
                    if indexed {
                        paint_items_indexed(&ix, &list.items, &mut cv, &page.fonts, scroll.0, scroll.1, view, fixed_origin);
                    } else {
                        paint_items(&list.items, &mut cv, &page.fonts, scroll.0, scroll.1, view, fixed_origin);
                    }
                    cv.data
                };
                let (a, b) = (raster(false), raster(true));
                if let Some(i) = a.iter().zip(&b).position(|(x, y)| x != y) {
                    panic!("{}: scale {scale} tile {tile:?} {size:?} scroll {scroll:?}: pixel ({},{}) linear {:06x} indexed {:06x} (sticky {sticky:?})", path.display(), i as u32 % size.0, i as u32 / size.0, a[i], b[i]);
                }
                tiles_done += 1;
                let kept: usize = ix.query(view, scroll, fixed_origin).iter().map(|r| r.len()).sum();
                skipped_units += list.items.len() - kept;
            }
        }
        pages_done += 1;
    }
    println!("{pages_done} pages, {tiles_done} tiles equal; {skipped_units} items skipped in total");
    assert!(pages_done > 50 && tiles_done > 1000);
}
