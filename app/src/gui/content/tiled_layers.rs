//! The tiled fixed, sticky and scrolling layers of the page (`RH_TILES=1`,
//! off with `RH_TILES_NO_LAYERS=1`).
//!
//! The layer plan splits the display list into runs that move differently
//! while the UI scrolls: viewport-fixed boxes, sticky boxes and the document
//! content painted above them. Each run is a transparent layer, cut into
//! 256 x 256 device pixel tiles of premultiplied ARGB:
//!
//! * a fixed run lives on a grid of viewport pixels and never moves;
//! * a scrolling run (document content above a fixed or sticky run) lives
//!   on the page's grid, like the base;
//! * a sticky run lives on the page's grid as painted at one scroll
//!   position. The box moves by the change of its displacement: tiles are
//!   kept and the window the frame shows slides over the grid (the box is
//!   painted again only when the move is not a whole number of device
//!   pixels at the same sub-pixel phase).
//!
//! Damage is per run: the run's items are compared with the ones the tiles
//! were rastered from and only the tiles the difference touches are
//! rastered again, so a change inside a whole-page fixed wrapper costs the
//! tiles it touches, not the layer. Tiles nothing can reach are empty and
//! cost no raster; tiles an opaque rectangle covers cost one raster.
//!
//! A tile is rastered over black and over white (see
//! `rabbithole_layout::paint::raster_layer_pixels`): the canvas has no alpha
//! channel and every primitive blends into it, so a direct premultiplied
//! raster would be a second implementation of all of them.

use super::tiles::{LayerInfo, TileBuf, TileData, TileKey, TileLayerKind, TileUpdate};
use rabbithole_engine::gfx::{FontContext, Rect};
use rabbithole_engine::layout::display_list::StickyAnchor;
use rabbithole_engine::layout::paint::parallel::{raster_tiles, TileJob, TileSource};
use rabbithole_engine::layout::paint::pool::{Priority, RasterPool};
use rabbithole_engine::layout::paint::{
    raster_tile_indexed, sticky_shift, LayerMotion, LayerTile, PageLayer, TileRect, TileRef, TileView, TILE_SIZE,
};
use rabbithole_engine::layout::DisplayList;
use rabbithole_engine::layout::{items_damage, DisplayItem, ItemIndex, LayerKind, StickyPatch};
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

const TS: i32 = TILE_SIZE as i32;
/// Antialiasing and glyph overhang added around damage before it is mapped to tiles.
const DAMAGE_MARGIN: i64 = 2;
/// Tiles of all layers past which the page is not tiled this way.
const MAX_TILES: usize = 512;

#[derive(Clone)]
enum Content {
    Empty,
    Solid(u32),
    Pixels(Arc<Vec<u32>>),
}

#[derive(Clone)]
struct Tile {
    gen: u64,
    content: Content,
}

/// What one update did, for the counters.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct LayerWork {
    /// Tiles rastered (not empty, not reused).
    pub rastered: u32,
    /// Tiles of the windows that kept their raster.
    pub reused: u32,
    /// Tiles nothing can reach (no raster).
    pub empty: u32,
    pub raster_ns: u64,
    /// Runs with any tile rastered.
    pub runs_rastered: u32,
}

/// Where a sticky run's tiles were rastered: the state its items carry.
#[derive(Clone, Copy, PartialEq)]
struct StickyBase {
    patch: StickyPatch,
    viewport: (f32, f32),
    at: (f32, f32),
    shift: (f32, f32),
}

/// What the window of the tiles is made of (a change drops the tiles).
#[derive(Clone, Copy, PartialEq)]
struct RunKey {
    kind: u8,
    width: u32,
    scale: f32,
    fonts: (u64, u64),
}

struct Run {
    kind: LayerKind,
    key: RunKey,
    /// The items the tiles were rastered from (a sticky run: with the
    /// displacement it was rastered at).
    items: Vec<DisplayItem>,
    index: Option<Arc<ItemIndex>>,
    tiles: HashMap<(i32, i32), Tile>,
    base: Option<StickyBase>,
    /// The layer as `PageLayer` bands, kept while nothing changed.
    page_layer: Option<(Arc<PageLayer>, PageKey)>,
    /// Tiles of this run were rastered since `page_layer` was made.
    version: u64,
}

#[derive(Clone, Copy, PartialEq)]
struct PageKey {
    version: u64,
    origin: (i32, i32),
    size: (u32, u32),
    motion: LayerMotion,
}

/// The window of a run that a frame shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Window {
    /// Grid position of the window's top-left corner.
    pub origin: (i32, i32),
    pub size: (u32, u32),
}

pub(super) struct TiledLayers {
    runs: Vec<Run>,
    /// Counts the tiles ever rastered here: never repeats for a layer id,
    /// so a receiver that keeps tiles by key and generation is never fooled
    /// by a layer that changed kind.
    gen: u64,
    pub totals: LayerWork,
}

/// The inputs of one paint.
pub(super) struct LayerInput<'a> {
    /// The page's display list items and its page-scrolled sticky boxes.
    pub items: &'a [DisplayItem],
    pub sticky: &'a [StickyPatch],
    pub runs: &'a [(LayerKind, Range<usize>)],
    pub fonts: &'a FontContext,
    pub font_generation: (u64, u64),
    pub scale: f32,
    /// Device size of the viewport (the window of a fixed run).
    pub viewport_dev: (u32, u32),
    /// The page canvas' window on the page's grid.
    pub canvas: Window,
    /// Page scroll and viewport in CSS px (a sticky box's place).
    pub page_scroll: (f32, f32),
    pub viewport_css: (f32, f32),
}

/// One run after an update: what a frame needs of it.
pub(super) struct RunFrame {
    pub kind: TileLayerKind,
    pub window: Window,
    pub sticky: Option<StickyAnchor>,
    pub motion: LayerMotion,
}

/// Why the page cannot be tiled this way.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Decline {
    Kind,
    Whole,
    Anchor,
    Size,
}

impl TiledLayers {
    pub fn new() -> TiledLayers {
        TiledLayers { runs: Vec::new(), gen: 1 << 40, totals: LayerWork::default() }
    }

    pub fn reset(&mut self) {
        self.runs.clear();
    }

    /// Counts the tiles rastered: it differs between two calls when a tile
    /// of any run changed.
    pub fn generation(&self) -> u64 {
        self.gen
    }

    /// Can the plan's runs be tiled? (Backdrop runs, 3D planes and anchors
    /// that cannot be described are painted the old way.)
    pub fn check(input: &LayerInput) -> Result<(), Decline> {
        let mut tiles = 0usize;
        for (kind, range) in input.runs {
            match kind {
                LayerKind::Fixed | LayerKind::Scroll => {}
                LayerKind::Sticky(n) => {
                    let Some(p) = input.sticky.get(*n) else { return Err(Decline::Anchor) };
                    if p.port.is_some() || p.viewport_anchor(input.viewport_css).is_none() || !matches!(input.items.get(range.start), Some(DisplayItem::PushTransform(_))) {
                        return Err(Decline::Anchor);
                    }
                }
                LayerKind::FixedBackdrop | LayerKind::StickyBackdrop(_) => return Err(Decline::Kind),
            }
            if super::tiled::needs_whole_paint(&input.items[range.clone()]) {
                return Err(Decline::Whole);
            }
            let (w, h) = if *kind == LayerKind::Fixed { input.viewport_dev } else { input.canvas.size };
            tiles += ((w as usize).div_ceil(TILE_SIZE as usize) + 1) * ((h as usize).div_ceil(TILE_SIZE as usize) + 1);
        }
        if tiles > MAX_TILES {
            return Err(Decline::Size);
        }
        Ok(())
    }

    /// Bring every run's tiles up to date. Returns, per run, its window
    /// and motion; the tiles are read with [`TiledLayers::updates`] and
    /// [`TiledLayers::page_layer`].
    pub fn update(&mut self, input: &LayerInput, work: &mut LayerWork) -> Vec<RunFrame> {
        // Runs are matched by position and kind; any other plan starts over.
        let same_plan = self.runs.len() == input.runs.len() && self.runs.iter().zip(input.runs).all(|(r, (k, _))| r.kind == *k);
        if !same_plan {
            self.runs.clear();
        }
        let mut frames = Vec::with_capacity(input.runs.len());
        for (i, (kind, range)) in input.runs.iter().enumerate() {
            if self.runs.len() <= i {
                self.runs.push(Run { kind: *kind, key: RunKey { kind: 255, width: 0, scale: 0.0, fonts: (0, 0) }, items: Vec::new(), index: None, tiles: HashMap::new(), base: None, page_layer: None, version: 0 });
            }
            let f = self.update_run(i, *kind, &input.items[range.clone()], input, work);
            frames.push(f);
        }
        self.totals.rastered += work.rastered;
        self.totals.reused += work.reused;
        self.totals.empty += work.empty;
        self.totals.raster_ns += work.raster_ns;
        self.totals.runs_rastered += work.runs_rastered;
        frames
    }

    fn update_run(&mut self, i: usize, kind: LayerKind, items: &[DisplayItem], input: &LayerInput, work: &mut LayerWork) -> RunFrame {
        let s = input.scale;
        let run = &mut self.runs[i];
        let size = if kind == LayerKind::Fixed { input.viewport_dev } else { input.canvas.size };
        let key = RunKey { kind: match kind { LayerKind::Fixed => 0, LayerKind::Scroll => 1, _ => 2 }, width: size.0, scale: s, fonts: input.font_generation };
        if run.key != key {
            run.tiles.clear();
            run.items.clear();
            run.index = None;
            run.base = None;
            run.key = key;
            run.version += 1;
        }
        // The window of this run on its own grid.
        let mut origin = if kind == LayerKind::Fixed { (0, 0) } else { input.canvas.origin };
        let mut anchor = None;
        let mut motion = if kind == LayerKind::Fixed { LayerMotion::Fixed } else { LayerMotion::Scroll };
        // What the items changed: everything, or these rectangles; or nothing.
        let mut invalidate: Option<Option<Vec<Rect>>> = None;
        let mut base = run.base;
        if let LayerKind::Sticky(n) = kind {
            let patch = input.sticky[n];
            let at = input.page_scroll;
            motion = LayerMotion::Sticky { patch, viewport: input.viewport_css, at };
            anchor = patch.viewport_anchor(input.viewport_css);
            let shift = sticky_shift(motion, (0.0, 0.0), s);
            let same_inside = !run.items.is_empty() && run.items.len() == items.len()
                && matches!(items[0], DisplayItem::PushTransform(_)) && matches!(run.items[0], DisplayItem::PushTransform(_))
                && DisplayList::same_fixed_items(&run.items[1..], &items[1..]);
            // Painted at `old`, shown for the scroll now: a move by whole device pixels at the same phase keeps the raster.
            let moved = run.base.filter(|_| same_inside).and_then(|old| {
                let rect = |at: (f32, f32), v: (f32, f32)| Rect::new(at.0, at.1, v.0, v.1);
                let d0 = old.patch.offset(rect(old.at, old.viewport));
                let d1 = patch.offset(rect(at, input.viewport_css));
                let dx = (d1.0 - d0.0) * s + shift.0 - old.shift.0;
                let dy = (d1.1 - d0.1) * s + shift.1 - old.shift.1;
                let (rx, ry) = (dx.round(), dy.round());
                (old.patch == patch && old.viewport == input.viewport_css && (dx - rx).abs() < 1e-3 && (dy - ry).abs() < 1e-3 && rx.abs() < 1e6 && ry.abs() < 1e6)
                    .then_some((rx as i32, ry as i32))
            });
            match moved {
                Some((rx, ry)) => origin = (input.canvas.origin.0 - rx, input.canvas.origin.1 - ry),
                None => {
                    invalidate = Some(None);
                    base = Some(StickyBase { patch, viewport: input.viewport_css, at, shift });
                }
            }
        } else if run.items.is_empty() {
            invalidate = Some(None);
        } else if !DisplayList::same_fixed_items(&run.items, items) {
            invalidate = Some(items_damage(&run.items, items, (0.0, 0.0)));
        }
        let window = Window { origin, size };
        // Damage: drop the tiles it touches (or all of them).
        match &invalidate {
            Some(None) => run.tiles.clear(),
            Some(Some(rects)) => {
                'rects: for r in rects {
                    if !(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()) {
                        run.tiles.clear();
                        break 'rects;
                    }
                    let sd = s as f64;
                    let (x0, y0) = ((r.x as f64 * sd).floor() as i64 - DAMAGE_MARGIN, (r.y as f64 * sd).floor() as i64 - DAMAGE_MARGIN);
                    let (x1, y1) = ((r.right() as f64 * sd).ceil() as i64 + DAMAGE_MARGIN, (r.bottom() as f64 * sd).ceil() as i64 + DAMAGE_MARGIN);
                    let (c0, c1) = (x0.div_euclid(TS as i64), (x1 - 1).div_euclid(TS as i64));
                    let (r0, r1) = (y0.div_euclid(TS as i64), (y1 - 1).div_euclid(TS as i64));
                    if (c1 - c0 + 1).saturating_mul(r1 - r0 + 1) > 4096 {
                        run.tiles.clear();
                        break 'rects;
                    }
                    for row in r0..=r1 {
                        for col in c0..=c1 {
                            run.tiles.remove(&(col as i32, row as i32));
                        }
                    }
                }
            }
            None => {}
        }
        if invalidate.is_some() {
            run.items = items.to_vec();
            run.index = None;
            run.base = base;
            run.version += 1;
        }
        // Tiles under the window.
        let (col0, row0) = (origin.0.div_euclid(TS), origin.1.div_euclid(TS));
        let (col1, row1) = ((origin.0 + window.size.0 as i32 - 1).div_euclid(TS), (origin.1 + window.size.1 as i32 - 1).div_euclid(TS));
        run.tiles.retain(|&(c, r), _| c >= col0 && c <= col1 && r >= row0 && r <= row1);
        let mut jobs: Vec<TileJob> = Vec::new();
        let mut tags: Vec<(i32, i32)> = Vec::new();
        for row in row0..=row1 {
            for col in col0..=col1 {
                if run.tiles.contains_key(&(col, row)) {
                    work.reused += 1;
                    continue;
                }
                jobs.push(TileJob { rect: TileRect::new(col * TS, row * TS, TILE_SIZE, TILE_SIZE), priority: Priority::Fixed });
                tags.push((col, row));
            }
        }
        if !jobs.is_empty() {
            let t = Instant::now();
            if run.index.is_none() {
                run.index = Some(Arc::new(ItemIndex::build_items(&run.items, &[])));
            }
            let index = run.index.clone().expect("index");
            let view = TileView::layer(s, run.base.map_or((0.0, 0.0), |b| b.shift));
            let pixels = raster(&run.items, &index, input.fonts, &view, &jobs);
            let mut any = false;
            for ((col, row), px) in tags.into_iter().zip(pixels) {
                let content = match LayerTile::classify(Arc::try_unwrap(px).unwrap_or_else(|a| (*a).clone())) {
                    LayerTile::Empty => { work.empty += 1; Content::Empty }
                    LayerTile::Solid(p) => { work.rastered += 1; any = true; Content::Solid(p) }
                    LayerTile::Pixels(v) => { work.rastered += 1; any = true; Content::Pixels(Arc::new(v)) }
                };
                self.gen += 1;
                run.tiles.insert((col, row), Tile { gen: self.gen, content });
            }
            // (Empty tiles count as new generations too: a frame lists only tiles with ink, so an
            // emptied tile changes what is listed.)
            run.version += 1;
            if any {
                work.runs_rastered += 1;
            }
            work.raster_ns += t.elapsed().as_nanos() as u64;
        }
        RunFrame { kind: match kind { LayerKind::Fixed => TileLayerKind::Fixed, LayerKind::Scroll => TileLayerKind::Scroller, _ => TileLayerKind::Sticky }, window, sticky: anchor, motion }
    }

    /// The tiles of run `i` with ink, as a frame lists them for layer `id`.
    pub fn updates(&self, i: usize, id: u16) -> Vec<TileUpdate> {
        let Some(run) = self.runs.get(i) else { return Vec::new() };
        let mut out = Vec::new();
        for (&(col, row), t) in &run.tiles {
            let data = match &t.content {
                Content::Empty => continue,
                Content::Solid(p) => TileData::Solid(*p),
                Content::Pixels(a) => match TileBuf::owned(a.clone()) {
                    Some(b) => TileData::Pixels(b),
                    None => continue,
                },
            };
            out.push(TileUpdate { key: TileKey { layer: id, col, row }, gen: t.gen, data });
        }
        out
    }

    /// Run `i` as a `PageLayer` over the window `f` (the same Arc while nothing changed).
    pub fn page_layer(&mut self, i: usize, f: &RunFrame) -> Option<Arc<PageLayer>> {
        let run = self.runs.get_mut(i)?;
        let key = PageKey { version: run.version, origin: f.window.origin, size: f.window.size, motion: f.motion };
        if let Some((l, k)) = &run.page_layer {
            if *k == key {
                return (!l.is_empty()).then(|| l.clone());
            }
        }
        let tiles = &run.tiles;
        let layer = PageLayer::from_tile_rows(f.window.size.0, f.window.size.1, f.window.origin, TILE_SIZE, f.motion, |c, r| match tiles.get(&(c, r)).map(|t| &t.content) {
            Some(Content::Solid(p)) => TileRef::Solid(*p),
            Some(Content::Pixels(a)) => TileRef::Pixels(a),
            _ => TileRef::Empty,
        });
        let layer = Arc::new(layer);
        run.page_layer = Some((layer.clone(), key));
        (!layer.is_empty()).then_some(layer)
    }

    /// The `LayerInfo` of run `i` as layer `id` of a tree.
    pub fn info(&self, f: &RunFrame, id: u16) -> LayerInfo {
        LayerInfo { id, kind: f.kind, origin_dev: f.window.origin, size_dev: f.window.size, offset_dev: (0, 0), opaque: false, sticky: f.sticky }
    }
}

/// Raster `jobs` of a layer's run: in the raster pool when there is more
/// than one tile and the pool has threads, else here.
fn raster(items: &[DisplayItem], index: &ItemIndex, fonts: &FontContext, view: &TileView, jobs: &[TileJob]) -> Vec<Arc<Vec<u32>>> {
    let pool = RasterPool::global();
    let here = |j: &TileJob| Arc::new(raster_tile_indexed(items, index, j.rect, view, fonts).data);
    if pool.threads() > 0 && jobs.len() > 1 && rabbithole_engine::tiles::feature("POOL") {
        let src = TileSource { items, index: Some(index), view: *view };
        let (done, _) = raster_tiles(pool, &src, fonts, jobs);
        return done.into_iter().zip(jobs).map(|(d, j)| d.pixels.unwrap_or_else(|_| here(j))).collect();
    }
    jobs.iter().map(here).collect()
}

static LAYERS_TEST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Tests: force the tiled layers on or off (`None`: as the environment says).
#[cfg(test)]
pub(super) fn set_layers_test_override(on: Option<bool>) {
    LAYERS_TEST.store(match on { None => 0, Some(true) => 1, Some(false) => 2 }, std::sync::atomic::Ordering::Relaxed);
}

/// Are the layers tiled when the base is (`RH_TILES=1`, not switched off by `RH_TILES_NO_LAYERS=1`)?
pub(super) fn layers_on() -> bool {
    match LAYERS_TEST.load(std::sync::atomic::Ordering::Relaxed) {
        1 => return super::tiled::base_on(),
        2 => return false,
        _ => {}
    }
    super::tiled::base_on() && rabbithole_engine::tiles::feature("LAYERS")
}
