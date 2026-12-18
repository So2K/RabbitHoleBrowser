//! The compositing plan of one window frame: which textured or solid
//! rectangles of the page the GPU draws, in order, and when it must not
//! (the CPU composes the page area instead). Pure logic over the frame the
//! window is about to show; no GL, no `&App`, and the plan is `Send`.
//!
//! Positions come from [`Frame::placement`], [`Frame::painted_origin`],
//! [`Frame::tile_layer_origin`] and [`PageLayer::position`], the functions
//! [`Frame::present`] itself uses, and every clip repeats the integer
//! arithmetic of the CPU blits, so a software execution of a plan equals the
//! CPU composition pixel for pixel (the oracle tests in `exec.rs`).
//!
//! The decision "may the GPU draw this page" is an allow-list: anything the
//! caller does not vouch for through [`Clearances`] sends the frame to the
//! CPU, whose composed page area is then uploaded as the window texture.

use super::sprites;
use crate::gui::content::tiles::{tree_valid, TileData, TileLayerKind, TILE_PIXELS};
use crate::gui::content::{clip_ints, Frame, TileBuf, TileKey};
use rabbithole_engine::gfx::{Color, Rect};
use rabbithole_engine::layout::paint::{PageLayer, TILE_SIZE};
use std::collections::HashSet;
use std::sync::Arc;

const TS: i32 = TILE_SIZE as i32;

/// Identifies a tab in the cache (its textures are dropped with it).
pub type TabId = u64;

/// Integer rectangle in device px.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct IRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl IRect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> IRect {
        IRect { x, y, w, h }
    }
    pub fn right(&self) -> i32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn intersect(&self, o: &IRect) -> IRect {
        let (x0, y0) = (self.x.max(o.x), self.y.max(o.y));
        let (x1, y1) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        IRect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
    pub fn intersects(&self, o: &IRect) -> bool {
        !self.intersect(o).is_empty()
    }
    pub fn grow(&self, by: i32) -> IRect {
        IRect::new(self.x - by, self.y - by, self.w + 2 * by, self.h + 2 * by)
    }
    fn from_ints((x0, y0, x1, y1): (i32, i32, i32, i32)) -> IRect {
        IRect::new(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0))
    }
}

/// What a quad shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TexKey {
    /// A 256 x 256 tile of a tab's frame.
    Tile { tab: TabId, key: TileKey },
    /// A cell (at most 256 x 256 px) of one raster band of a [`PageLayer`]:
    /// the layer is named by the address of its `Arc` (the cache holds a
    /// `Weak` so that the address cannot be reused while it is cached).
    Piece { layer: usize, band: u32, col: u16, row: u16 },
    /// A scrollbar part (see `sprites.rs`).
    Sprite(sprites::SpriteKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// One colour: `0x00RRGGBB` with [`Blend::Opaque`], premultiplied ARGB
    /// with [`Blend::Over`].
    Solid(u32),
    /// A texture slot of the cache (raw `u32` pixels as the rasterizer
    /// wrote them).
    Tex(TexKey),
    /// The window texture (what the CPU painted: chrome, or the whole page
    /// area when the CPU composes): the quad's pixels are those of the same
    /// window position.
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Blend {
    /// Replace: the alpha of the source is ignored.
    Opaque,
    /// Premultiplied source-over.
    Over,
}

/// A rectangle drawn at whole device px, 1:1 (nearest sampling is exact).
/// `dest` is already clipped: it lies inside the target and the page area
/// (or, for [`Source::Window`], outside it), and `src` is the texel of the
/// texture (cell, tile, sprite) that its top-left pixel shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Quad {
    pub source: Source,
    pub dest: IRect,
    pub src: (i32, i32),
    pub blend: Blend,
    /// Reserved for animated layers (1.0 now).
    pub opacity: f32,
}

/// Why the GPU does not draw the page area of a frame itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpuReason {
    /// The tab shows no frame yet.
    NoFrame,
    /// The base layer is a canvas (flattened or untiled frame).
    CanvasFrame,
    InvalidTree,
    /// A cross-site frame is embedded and its pixels cannot be patched in
    /// (they cover too much of the page, or the caller did not vouch).
    Embeds,
    /// A video picture is composited into the page right now and the
    /// patch did not apply (it covers too much of the page).
    Video,
    /// The caller did not prove this overlay absent.
    Unproven(&'static str),
    /// The target size is unusable (zero, or a destroyed window's).
    Target,
    /// The texture cache could not hold what the page area shows.
    CacheFull,
}

impl CpuReason {
    /// A counter name.
    pub fn label(&self) -> &'static str {
        match self {
            CpuReason::NoFrame => "no-frame",
            CpuReason::CanvasFrame => "canvas-frame",
            CpuReason::InvalidTree => "invalid-tree",
            CpuReason::Embeds => "embeds",
            CpuReason::Video => "video",
            CpuReason::Unproven(n) => n,
            CpuReason::Target => "target",
            CpuReason::CacheFull => "cache-full",
        }
    }
}

/// What the caller knows is NOT painted into the page area by the CPU. Every
/// field defaults to false (unproven): the GPU draws only when all are true.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Clearances {
    /// No live cross-site child frame in the tab.
    pub no_embeds: bool,
    /// No embedded-frame placeholder panels or select popups.
    pub no_placeholders: bool,
    pub no_isolation_notice: bool,
    pub no_button_press: bool,
    /// No hang or crash notice bar.
    pub no_notice_bars: bool,
    pub no_toasts: bool,
    /// No menu, dropdown, context menu or suggestion list.
    pub no_popups: bool,
    /// No stats, perf or status overlay over the page.
    pub no_debug_overlays: bool,
}

impl Clearances {
    /// Everything proven absent (tests).
    pub fn all() -> Clearances {
        Clearances { no_embeds: true, no_placeholders: true, no_isolation_notice: true, no_button_press: true, no_notice_bars: true, no_toasts: true, no_popups: true, no_debug_overlays: true }
    }

    /// The first overlay the caller did not vouch for.
    pub fn first_unproven(&self) -> Option<CpuReason> {
        if !self.no_embeds {
            return Some(CpuReason::Embeds);
        }
        let list: [(bool, &'static str); 7] = [
            (self.no_placeholders, "placeholders"),
            (self.no_isolation_notice, "isolation-notice"),
            (self.no_button_press, "button-press"),
            (self.no_notice_bars, "notice-bars"),
            (self.no_toasts, "toasts"),
            (self.no_popups, "popups"),
            (self.no_debug_overlays, "debug-overlays"),
        ];
        list.into_iter().find(|(ok, _)| !ok).map(|(_, n)| CpuReason::Unproven(n))
    }
}

/// What the plan needs to know about the frame, apart from its tiles.
#[derive(Debug, Clone, Copy)]
pub struct Facts {
    pub has_frame: bool,
    pub tiled: bool,
    pub tree_ok: bool,
    /// The tree has a layer a compositor animates (transform / opacity):
    /// not drawn on the GPU yet.
    pub animated: bool,
    /// `frame.video` is non-empty and `Frame::present` would composite it
    /// (the scroll and the zoom are the ones the frame was painted for).
    pub video_now: bool,
}

/// Decide whether the CPU must compose the page area (`None`: the GPU may).
pub fn cpu_reason(f: &Facts, clear: &Clearances) -> Option<CpuReason> {
    if !f.has_frame {
        return Some(CpuReason::NoFrame);
    }
    if !f.tiled {
        return Some(CpuReason::CanvasFrame);
    }
    if !f.tree_ok {
        return Some(CpuReason::InvalidTree);
    }
    if f.animated {
        return Some(CpuReason::Unproven("animated-layers"));
    }
    if !clear.no_embeds {
        return Some(CpuReason::Embeds);
    }
    if f.video_now {
        return Some(CpuReason::Video);
    }
    clear.first_unproven()
}

/// The scrollbar thumb to draw over the page (the one overlay the GPU draws).
#[derive(Debug, Clone, Copy)]
pub struct ThumbSpec {
    /// `PageScrollbar::thumb`, device px.
    pub rect: Rect,
    pub color: Color,
}

#[derive(Debug, Clone, Copy)]
pub struct SceneConfig {
    /// Tiles within this many px of the page area are kept resident (and
    /// uploaded) before they scroll in, while the upload budget allows.
    pub prefetch_px: i32,
}

impl Default for SceneConfig {
    fn default() -> Self {
        SceneConfig { prefetch_px: TS }
    }
}

pub struct SceneInput<'a> {
    pub frame: Option<&'a Frame>,
    pub scroll: (f32, f32),
    pub scale: f32,
    /// The page area (`Chrome::page_area`), device px.
    pub area: Rect,
    /// The window canvas (content rect) size.
    pub target: (u32, u32),
    pub tab: TabId,
    pub clear: Clearances,
    pub thumb: Option<ThumbSpec>,
    pub patch: PatchInfo<'a>,
}

/// Rectangles of the page area the CPU composes while the GPU draws the
/// rest (see `patch.rs`); they are drawn from the window texture, over the
/// page. The default patches nothing and vouches for nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct PatchInfo<'a> {
    /// Whole device px inside the page area, merged (the caller composed
    /// them in the window canvas).
    pub rects: &'a [IRect],
    /// The rectangles include every place a video picture is composited.
    pub video_patched: bool,
}

/// A tile the frame shows, with the pixels to upload when the cache lacks
/// this version of it.
#[derive(Clone)]
pub struct NeededTile {
    pub key: TileKey,
    pub gen: u64,
    pub buf: TileBuf,
    /// Seen in the page area (else only a prefetch).
    pub visible: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeededPiece {
    /// Index into [`Needed::layers`].
    pub layer: usize,
    pub band: u32,
    pub col: u16,
    pub row: u16,
    /// Size of the cell (up to 256 x 256).
    pub w: u16,
    pub h: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeededSprite {
    pub key: sprites::SpriteKey,
}

/// The textures a plan draws from.
#[derive(Default, Clone)]
pub struct Needed {
    pub tab: TabId,
    pub tiles: Vec<NeededTile>,
    pub layers: Vec<Arc<PageLayer>>,
    pub pieces: Vec<NeededPiece>,
    pub sprites: Vec<NeededSprite>,
}

impl Needed {
    /// Textures the frame being drawn needs resident at once.
    pub fn pinned(&self) -> usize {
        self.tiles.iter().filter(|t| t.visible).count() + self.pieces.len() + self.sprites.len()
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct PlanStats {
    pub quads: u32,
    pub tile_quads: u32,
    pub solid_quads: u32,
    pub piece_quads: u32,
    /// Tiles the frame lists without pixels (they show the background).
    pub absent: u32,
    /// Rectangles the CPU composed (cross-site children, video) drawn from
    /// the window texture over the page.
    pub patch_quads: u32,
}

#[derive(Clone)]
pub struct ScenePlan {
    pub target: (u32, u32),
    /// The page area in whole device px: what `Frame::present` writes.
    pub area: IRect,
    /// In paint order. When `cpu` is set: one opaque window quad.
    pub quads: Vec<Quad>,
    pub needed: Needed,
    /// `Some`: the CPU composes the page area (it must run `Frame::present`
    /// into the window canvas) and the window texture shows it.
    pub cpu: Option<CpuReason>,
    pub stats: PlanStats,
}

/// The plan that shows the window texture as it is: the CPU composed the
/// page area into it (and `area` is where, as the plan reports it).
pub fn cpu_plan(target: (u32, u32), area: IRect, reason: CpuReason) -> ScenePlan {
    ScenePlan::cpu(target, area, reason)
}

impl ScenePlan {
    fn cpu(target: (u32, u32), area: IRect, reason: CpuReason) -> ScenePlan {
        let full = IRect::new(0, 0, target.0 as i32, target.1 as i32);
        let quads = if full.is_empty() { Vec::new() } else { vec![window_quad(full)] };
        ScenePlan { target, area, quads, needed: Needed::default(), cpu: Some(reason), stats: PlanStats::default() }
    }
}

fn window_quad(dest: IRect) -> Quad {
    Quad { source: Source::Window, dest, src: (dest.x, dest.y), blend: Blend::Opaque, opacity: 1.0 }
}

/// Largest window edge the GPU path accepts (a destroyed Android window
/// reports a negative error code as its size).
pub const MAX_TARGET_EDGE: u32 = 32768;

/// Collects the quads of one plan.
struct Builder {
    tab: TabId,
    area: IRect,
    prefetch: IRect,
    quads: Vec<Quad>,
    needed: Needed,
    stats: PlanStats,
    seen_tiles: HashSet<TileKey>,
    seen_pieces: HashSet<(usize, u32, u16, u16)>,
    seen_sprites: HashSet<sprites::SpriteKey>,
}

impl Builder {
    /// `dest` (whole px) shows `src` of the texture at its top-left corner;
    /// keep the part inside `clip`.
    fn push(&mut self, source: Source, dest: IRect, src: (i32, i32), clip: IRect, blend: Blend) -> bool {
        let r = dest.intersect(&clip);
        if r.is_empty() {
            return false;
        }
        let src = (src.0 + r.x - dest.x, src.1 + r.y - dest.y);
        self.quads.push(Quad { source, dest: r, src, blend, opacity: 1.0 });
        self.stats.quads += 1;
        true
    }

    /// The tiles of layer `layer` of the frame, the window's corner at
    /// (`x`, `y`): the base replaces what is below (`Blend::Opaque`), the
    /// others composite.
    fn tiles(&mut self, frame: &Frame, layer: usize, (x, y): (i32, i32), blend: Blend) {
        let Some(t) = frame.tiles.as_ref() else { return };
        let info = &t.tree.layers[layer];
        let (x0, y0) = info.origin_dev;
        // The part of the window that shows: inside the page area and the
        // window (as `TiledFrame::blit` and `blend` clip).
        let window = IRect::new(x, y, info.size_dev.0 as i32, info.size_dev.1 as i32);
        let clip = window.intersect(&self.area);
        let near = window.intersect(&self.prefetch);
        // Sorted by (layer, row, col): the layer's tiles are contiguous.
        let start = t.updates.partition_point(|u| (u.key.layer as usize) < layer);
        for u in t.updates[start..].iter().take_while(|u| u.key.layer as usize == layer) {
            let rect = IRect::new(x + u.key.col * TS - x0, y + u.key.row * TS - y0, TS, TS);
            let visible = rect.intersects(&clip);
            match &u.data {
                TileData::Solid(p) => {
                    if !visible {
                        continue;
                    }
                    // A layer's colour is premultiplied ARGB: nothing to draw
                    // for alpha 0. The base's is a plain colour.
                    if blend == Blend::Over && p >> 24 == 0 {
                        continue;
                    }
                    let c = if blend == Blend::Opaque { p & 0xff_ffff } else { *p };
                    if self.push(Source::Solid(c), rect, (0, 0), clip, blend) {
                        self.stats.solid_quads += 1;
                    }
                }
                TileData::Pixels(buf) if buf.as_slice().len() == TILE_PIXELS => {
                    let wanted = visible || (layer == 0 && rect.intersects(&near));
                    if !wanted {
                        continue;
                    }
                    let key = TexKey::Tile { tab: self.tab, key: u.key };
                    if visible && self.push(Source::Tex(key), rect, (0, 0), clip, blend) {
                        self.stats.tile_quads += 1;
                    }
                    if self.seen_tiles.insert(u.key) {
                        self.needed.tiles.push(NeededTile { key: u.key, gen: u.gen, buf: buf.clone(), visible });
                    } else if visible {
                        if let Some(n) = self.needed.tiles.iter_mut().find(|n| n.key == u.key) {
                            n.visible = true;
                        }
                    }
                }
                // Without pixels: the frame shows nothing there.
                _ => {
                    if visible && layer == 0 {
                        self.stats.absent += 1;
                    }
                }
            }
        }
    }

    /// One `PageLayer` placed with its corner at `at`, clipped like
    /// `PageLayer::paint` (which truncates, it does not round).
    fn page_layer(&mut self, layer: &Arc<PageLayer>, area: Rect, at: (f32, f32), target: (u32, u32)) {
        let win = Rect::new(0.0, 0.0, target.0 as f32, target.1 as f32);
        for band in layer.solid_bands() {
            let (top, rows, width, color) = band.parts();
            let rect = Rect::new(at.0, at.1 + top as f32, width as f32, rows as f32);
            let clip = rect.intersect(&area).intersect(&win);
            if clip.is_empty() {
                continue;
            }
            let (left, right) = (clip.x as usize, (clip.right() as usize).min(target.0 as usize));
            if left >= right {
                continue;
            }
            let (y0, y1) = (clip.y as usize, (clip.bottom() as usize).min(target.1 as usize));
            if y1 <= y0 {
                continue;
            }
            let dest = IRect::new(left as i32, y0 as i32, (right - left) as i32, (y1 - y0) as i32);
            if self.push(Source::Solid(color), dest, (0, 0), IRect::new(0, 0, target.0 as i32, target.1 as i32), Blend::Over) {
                self.stats.solid_quads += 1;
            }
        }
        let mut layer_index: Option<usize> = None;
        for (bi, (bounds, band)) in layer.band_list().iter().enumerate() {
            let (width, pixels) = band.parts();
            let rows = pixels.len() / width.max(1);
            let dest = bounds.translate(at.0, at.1);
            let band_rect = Rect::new(dest.x, dest.y, width as f32, rows as f32);
            let clip = dest.intersect(&area).intersect(&band_rect).intersect(&win);
            if clip.is_empty() {
                continue;
            }
            let x0 = clip.x as usize;
            let n = (clip.right() as usize).saturating_sub(x0);
            let (y0, y1) = (clip.y as usize, clip.bottom() as usize);
            if n == 0 || y1 <= y0 {
                continue;
            }
            // The band pixels that land there (as `RasterForeground::paint`
            // indexes them).
            let (sx, sy) = (x0 as i32 - dest.x as i32, y0 as i32 - dest.y as i32);
            let local = IRect::new(sx, sy, n as i32, (y1 - y0) as i32).intersect(&IRect::new(0, 0, width as i32, rows as i32));
            if local.is_empty() {
                continue;
            }
            let origin = (x0 as i32 + (local.x - sx), y0 as i32 + (local.y - sy));
            let li = *layer_index.get_or_insert_with(|| {
                self.needed.layers.push(layer.clone());
                self.needed.layers.len() - 1
            });
            let addr = Arc::as_ptr(layer) as usize;
            for pr in (local.y / TS)..=((local.bottom() - 1) / TS) {
                for pc in (local.x / TS)..=((local.right() - 1) / TS) {
                    let cell = IRect::new(pc * TS, pr * TS, (width as i32 - pc * TS).min(TS), (rows as i32 - pr * TS).min(TS));
                    let part = local.intersect(&cell);
                    if part.is_empty() {
                        continue;
                    }
                    let dest = IRect::new(origin.0 + part.x - local.x, origin.1 + part.y - local.y, part.w, part.h);
                    let key = TexKey::Piece { layer: addr, band: bi as u32, col: pc as u16, row: pr as u16 };
                    let all = IRect::new(0, 0, target.0 as i32, target.1 as i32);
                    if self.push(Source::Tex(key), dest, (part.x - cell.x, part.y - cell.y), all, Blend::Over) {
                        self.stats.piece_quads += 1;
                    }
                    if self.seen_pieces.insert((addr, bi as u32, pc as u16, pr as u16)) {
                        self.needed.pieces.push(NeededPiece { layer: li, band: bi as u32, col: pc as u16, row: pr as u16, w: cell.w as u16, h: cell.h as u16 });
                    }
                }
            }
        }
    }

    fn sprite(&mut self, key: sprites::SpriteKey, dest: IRect) {
        let all = self.area;
        if self.push(Source::Tex(TexKey::Sprite(key)), dest, (0, 0), all, Blend::Over) && self.seen_sprites.insert(key) {
            self.needed.sprites.push(NeededSprite { key });
        }
    }

    /// The scrollbar thumb, snapped to whole px (the CPU path paints it
    /// anti-aliased at a fractional position: a sub-pixel difference of an
    /// overlay, the one place the GPU path is not bit-identical).
    fn thumb(&mut self, spec: &ThumbSpec) {
        let r = spec.rect;
        let rect = IRect::new(r.x.round() as i32, r.y.round() as i32, r.w.round() as i32, r.h.round() as i32);
        if rect.w <= 0 || rect.h <= 0 || spec.color.a == 0 || rect.w > 256 || !rect.intersects(&self.area) {
            return;
        }
        let cap = (rect.w + 1) / 2;
        if rect.h <= 2 * cap {
            self.sprite(sprites::SpriteKey::new(rect.w, rect.h, spec.color, sprites::Part::Whole), rect);
            return;
        }
        let (w, color) = (rect.w, spec.color);
        let top = IRect::new(rect.x, rect.y, w, cap);
        let bottom = IRect::new(rect.x, rect.bottom() - cap, w, cap);
        let middle = IRect::new(rect.x, rect.y + cap, w, rect.h - 2 * cap);
        self.sprite(sprites::SpriteKey::new(w, 2 * cap, color, sprites::Part::Top), top);
        let fill = sprites::straight_colour(w, color);
        let area = self.area;
        if self.push(Source::Solid(fill), middle, (0, 0), area, Blend::Over) {
            self.stats.solid_quads += 1;
        }
        self.sprite(sprites::SpriteKey::new(w, 2 * cap, color, sprites::Part::Bottom), bottom);
    }
}

/// Plan the window frame. Never fails: a frame the GPU may not draw comes
/// back as a CPU plan (`cpu` set).
pub fn plan(inp: &SceneInput, cfg: &SceneConfig) -> ScenePlan {
    let (w, h) = inp.target;
    let none = IRect::new(0, 0, 0, 0);
    if w == 0 || h == 0 || w > MAX_TARGET_EDGE || h > MAX_TARGET_EDGE {
        return ScenePlan::cpu(inp.target, none, CpuReason::Target);
    }
    let Some(ints) = clip_ints(w, h, inp.area) else {
        return ScenePlan::cpu(inp.target, none, CpuReason::Target);
    };
    let area = IRect::from_ints(ints);
    let frame = inp.frame;
    let tiles = frame.and_then(|f| f.tiles.as_ref());
    let facts = Facts {
        has_frame: frame.is_some(),
        tiled: tiles.is_some(),
        tree_ok: tiles.is_some_and(|t| tree_valid(&t.tree)),
        animated: tiles.is_some_and(|t| t.tree.layers.iter().any(|l| l.kind == TileLayerKind::Animated)),
        video_now: !inp.patch.video_patched && frame.is_some_and(|f| !f.video.is_empty() && inp.scroll == f.scroll && inp.scale == f.scale),
    };
    if let Some(reason) = cpu_reason(&facts, &inp.clear) {
        return ScenePlan::cpu(inp.target, area, reason);
    }
    let (Some(frame), Some(t)) = (frame, tiles) else { unreachable!("cpu_reason checked the frame") };
    let mut b = Builder {
        tab: inp.tab,
        area,
        prefetch: area.grow(cfg.prefetch_px.max(0)),
        quads: Vec::new(),
        needed: Needed { tab: inp.tab, ..Needed::default() },
        stats: PlanStats::default(),
        seen_tiles: HashSet::new(),
        seen_pieces: HashSet::new(),
        seen_sprites: HashSet::new(),
    };
    let target_rect = IRect::new(0, 0, w as i32, h as i32);
    // What the CPU painted outside the page area: chrome.
    for strip in [
        IRect::new(0, 0, w as i32, area.y),
        IRect::new(0, area.bottom(), w as i32, h as i32 - area.bottom()),
        IRect::new(0, area.y, area.x, area.h),
        IRect::new(area.right(), area.y, w as i32 - area.right(), area.h),
    ] {
        let s = strip.intersect(&target_rect);
        if !s.is_empty() {
            b.quads.push(window_quad(s));
            b.stats.quads += 1;
        }
    }
    // The page background where the frame has no pixels.
    let covers = frame.covers_area(w, h, inp.area, inp.scroll, inp.scale);
    if !covers {
        let bg = if frame.background.a > 0 { Color { a: 255, ..frame.background } } else { Color::WHITE };
        b.push(Source::Solid(bg.to_u32()), area, (0, 0), area, Blend::Opaque);
        b.stats.solid_quads += 1;
    }
    let (s, fx, fy) = frame.placement(inp.area, inp.scroll, inp.scale);
    let base = (fx as i32, fy as i32);
    b.tiles(frame, 0, base, Blend::Opaque);
    let painted = frame.painted_origin(inp.area, s);
    for (i, info) in t.tree.layers.iter().enumerate().skip(1) {
        if info.kind == TileLayerKind::Base {
            continue;
        }
        let at = frame.tile_layer_origin(info, inp.area, base, painted, inp.scroll, s);
        b.tiles(frame, i, at, Blend::Over);
    }
    let (canvas, painted) = ((base.0 as f32, base.1 as f32), (painted.0 as f32, painted.1 as f32));
    for layer in &frame.layers {
        let at = layer.position(inp.area, canvas, painted, inp.scroll, s);
        b.page_layer(layer, inp.area, at, inp.target);
    }
    // What the CPU composed in the page area (children, video): the window
    // texture shows it over the page, under the scrollbar.
    for r in inp.patch.rects {
        let d = r.intersect(&area).intersect(&target_rect);
        if !d.is_empty() {
            b.quads.push(window_quad(d));
            b.stats.quads += 1;
            b.stats.patch_quads += 1;
        }
    }
    if let Some(thumb) = &inp.thumb {
        b.thumb(thumb);
    }
    ScenePlan { target: inp.target, area, quads: b.quads, needed: b.needed, cpu: None, stats: b.stats }
}
