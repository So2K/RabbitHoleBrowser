//! Tiled versus whole-surface painting of a loaded page: the golden check of
//! the tile rasterizer. The page's display list is painted once the way a
//! full paint does ([`Engine::render_scaled`]) and once as a grid of tiles
//! ([`rabbithole_layout::paint::raster_grid`]); the two must be identical.

use crate::{Engine, Page};
use rabbithole_gfx::Canvas;
use rabbithole_layout::paint::{compare, item_kinds_in, items_at, raster_grid, PixelDiff, TileView, TILE_SIZE};

/// The result for one page at one scale.
#[derive(Debug, Clone)]
pub struct GoldenResult {
    pub scale: f32,
    /// Size of the compared surface in device pixels.
    pub width: u32,
    pub height: u32,
    pub tiles: (u32, u32),
    pub diff: PixelDiff,
    /// Kinds of the display items overlapping the first differing pixels.
    pub kinds: Vec<String>,
    /// For the first differing pixels: (x, y, whole, tiled) and the items at it.
    pub details: Vec<String>,
}

impl GoldenResult {
    pub fn identical(&self) -> bool {
        self.diff.pixels == 0
    }
}

/// Paint the page's display list over `viewport width` by `min(document
/// height, max_height)` CSS px at `scale` untiled and tiled (`tile` device px
/// tiles) and compare.
pub fn compare_page(engine: &Engine, page: &Page, scale: f32, max_height: f32, tile: u32) -> GoldenResult {
    let css_w = page.viewport.width.max(1.0);
    let css_h = page.layout.height.max(1.0).min(max_height).max(1.0);
    let (w, h) = ((css_w * scale).ceil() as u32, (css_h * scale).ceil() as u32);
    let mut whole = Canvas::new(w, h);
    engine.render_scaled(page, &mut whole, 0.0, 0.0, scale);
    let list = engine.display_list_to_paint(page);
    let view = TileView { scale, scroll: (0.0, 0.0), fixed_origin: (0.0, 0.0), background: page.background };
    let tiled = raster_grid(&list.items, w, h, tile, &view, &page.fonts);
    let diff = compare(&whole, &tiled);
    // What the first differing pixels are made of.
    let mut kinds: Vec<String> = Vec::new();
    for &(x, y, _, _) in &diff.samples {
        for k in item_kinds_in(&list.items, (x, y, x + 1, y + 1), &view) {
            if !kinds.contains(&k) {
                kinds.push(k);
            }
        }
    }
    let details = diff.samples.iter().take(4).map(|&(x, y, a, b)| format!("({x},{y}) {a:06x}/{b:06x}: {}", items_at(&list.items, x, y, &view).join(" | "))).collect();
    GoldenResult { scale, width: w, height: h, tiles: (w.div_ceil(tile), h.div_ceil(tile)), diff, kinds, details }
}

/// [`compare_page`] with the default tile size.
pub fn compare_page_default(engine: &Engine, page: &Page, scale: f32, max_height: f32) -> GoldenResult {
    compare_page(engine, page, scale, max_height, TILE_SIZE)
}
