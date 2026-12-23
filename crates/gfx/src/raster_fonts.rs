//! Fonts for painting from several threads. A [`RasterFonts`] is an immutable
//! snapshot of what one paint needs, made on the thread that owns the
//! [`FontContext`]: the parsed faces the text uses, the text already shaped
//! (size independent: [`ShapedRun`]) and the glyph store shared with the
//! context. Raster threads only position glyphs and rasterize them; they
//! never load, select or fall back to a font. [`TextRaster`] is what the
//! painters need, implemented by both the context (single thread) and the
//! snapshot.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crate::color_glyph::ColorGlyph;
use crate::facebytes::FaceBytes;
use crate::font::{bidi_override_prefix, line_metrics_of, shift_coverage, FontContext, FontId, GlyphBitmap, LineMetrics, ParsedFace, PlainGlyph, RunSeg, ShapedGlyph, ShapedRun, SANS, ZERO_WIDTH_GLYPH};
use crate::fxhash::FxHashMap;
use crate::glyph_raster::HintFace;
use crate::glyph_store::GlyphStore;
use crate::{MetricOverrides, PathSeg, Point, Rect, ShapeFeatures};

/// What text painting needs from the fonts.
pub trait TextRaster {
    /// Glyphs with pen positions, as [`FontContext::shape`].
    fn shape(&self, font: FontId, size: f32, text: &str, letter_spacing: f32) -> Vec<ShapedGlyph>;
    fn rasterize(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap>;
    fn rasterize_unhinted(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap>;
    fn rasterize_subpixel(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap>;
    /// [`TextRaster::rasterize_subpixel`] with a coverage for each of the
    /// three colour stripes of a pixel.
    fn rasterize_lcd(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap>;
    fn color_glyph(&self, font: FontId, glyph: u16, size: f32) -> Option<Arc<ColorGlyph>>;
    fn metrics(&self, font: FontId, size: f32) -> LineMetrics;
    /// Append the outline of one shaped glyph. False means that appending
    /// the entire glyph would exceed the path budget.
    fn append_glyph_path(&self, path: &mut Vec<PathSeg>, glyph: &ShapedGlyph, size: f32, origin: Point, limit: usize) -> bool {
        self.font_context().is_none_or(|f| f.append_glyph_path(path, glyph, size, origin, limit))
    }
    /// The full context, when this is one (SVG text and filters need it).
    fn font_context(&self) -> Option<&FontContext> {
        None
    }
}

impl TextRaster for FontContext {
    fn shape(&self, font: FontId, size: f32, text: &str, letter_spacing: f32) -> Vec<ShapedGlyph> {
        FontContext::shape(self, font, size, text, letter_spacing)
    }
    fn rasterize(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        FontContext::rasterize(self, font, glyph, size)
    }
    fn rasterize_unhinted(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        FontContext::rasterize_unhinted(self, font, glyph, size)
    }
    fn rasterize_subpixel(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap> {
        FontContext::rasterize_subpixel(self, font, glyph, size, quarter)
    }
    fn rasterize_lcd(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap> {
        rasterize_key(self, font, glyph, size, quarter % 4 | LCD, true)
    }
    fn color_glyph(&self, font: FontId, glyph: u16, size: f32) -> Option<Arc<ColorGlyph>> {
        FontContext::color_glyph(self, font, glyph, size)
    }
    fn metrics(&self, font: FontId, size: f32) -> LineMetrics {
        FontContext::metrics(self, font, size)
    }
    fn font_context(&self) -> Option<&FontContext> {
        Some(self)
    }
}

impl TextRaster for std::rc::Rc<FontContext> {
    fn shape(&self, font: FontId, size: f32, text: &str, letter_spacing: f32) -> Vec<ShapedGlyph> {
        FontContext::shape(self, font, size, text, letter_spacing)
    }
    fn rasterize(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        FontContext::rasterize(self, font, glyph, size)
    }
    fn rasterize_unhinted(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        FontContext::rasterize_unhinted(self, font, glyph, size)
    }
    fn rasterize_subpixel(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap> {
        FontContext::rasterize_subpixel(self, font, glyph, size, quarter)
    }
    fn rasterize_lcd(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap> {
        rasterize_key(&**self, font, glyph, size, quarter % 4 | LCD, true)
    }
    fn color_glyph(&self, font: FontId, glyph: u16, size: f32) -> Option<Arc<ColorGlyph>> {
        FontContext::color_glyph(self, font, glyph, size)
    }
    fn metrics(&self, font: FontId, size: f32) -> LineMetrics {
        FontContext::metrics(self, font, size)
    }
    fn font_context(&self) -> Option<&FontContext> {
        Some(self)
    }
}

/// Face data the rasterizing code reads, by resolved face index.
pub(crate) trait FaceAccess {
    fn store(&self) -> &GlyphStore;
    /// The face that stands for `idx` (the bundled sans if it cannot load).
    fn resolve(&self, idx: usize) -> usize;
    fn parsed(&self, idx: usize) -> Arc<ParsedFace>;
    fn hint(&self, idx: usize) -> Option<Arc<HintFace>>;
    fn bytes(&self, idx: usize) -> Option<FaceBytes>;
    fn has_color(&self, idx: usize) -> bool;
}

impl FaceAccess for FontContext {
    fn store(&self) -> &GlyphStore {
        &self.store
    }
    fn resolve(&self, idx: usize) -> usize {
        self.resolve_index(idx)
    }
    fn parsed(&self, idx: usize) -> Arc<ParsedFace> {
        self.face(idx)
    }
    fn hint(&self, idx: usize) -> Option<Arc<HintFace>> {
        self.hint_face(idx)
    }
    fn bytes(&self, idx: usize) -> Option<FaceBytes> {
        self.face_bytes(idx)
    }
    fn has_color(&self, idx: usize) -> bool {
        self.has_color_tables(idx)
    }
}

/// Both the context and a frozen raster snapshot expose the same outlines.
pub(crate) fn glyph_path(
    fonts: &impl FaceAccess,
    path: &mut Vec<PathSeg>,
    glyph: &ShapedGlyph,
    size: f32,
    origin: Point,
    limit: usize,
) -> bool {
    use crate::glyph_raster::Cmd;
    if glyph.glyph == ZERO_WIDTH_GLYPH { return true; }
    let Some(face) = fonts.hint(glyph.font.0) else { return true };
    let Some(outline) = face.outline(glyph.glyph) else { return true };
    if outline.len() > limit.saturating_sub(path.len()) { return false; }
    let scale = size / face.upem;
    let point = |x, y| Point::new(origin.x + glyph.x + glyph.dx + scale * x, origin.y - glyph.dy - scale * y);
    path.extend(outline.into_iter().map(|cmd| match cmd {
        Cmd::Move(x, y) => PathSeg::MoveTo(point(x, y)),
        Cmd::Line(x, y) => PathSeg::LineTo(point(x, y)),
        Cmd::Quad(cx, cy, x, y) => PathSeg::QuadTo(point(cx, cy), point(x, y)),
        Cmd::Cubic(ax, ay, bx, by, x, y) => PathSeg::CubicTo(point(ax, ay), point(bx, by), point(x, y)),
        Cmd::Close => PathSeg::Close,
    }));
    true
}

/// Visit bounded batches of whole glyphs. Discard outlines outside the
/// expanded clip before flattening and widening them for a stroke.
pub fn glyph_paths(
    fonts: &dyn TextRaster,
    glyphs: &[ShapedGlyph],
    size: f32,
    origin: Point,
    clip: Option<Rect>,
    mut paint: impl FnMut(&[PathSeg]),
) {
    const MAX_SEGMENTS: usize = 8192;
    let mut path = Vec::new();
    for glyph in glyphs {
        let mut start = path.len();
        if !fonts.append_glyph_path(&mut path, glyph, size, origin, MAX_SEGMENTS) {
            if start == 0 { continue; }
            paint(&path);
            path.clear();
            start = 0;
            // A glyph larger than the entire budget omits its stroke.
            fonts.append_glyph_path(&mut path, glyph, size, origin, MAX_SEGMENTS);
        }
        if clip.is_some_and(|r| outside_clip(&path[start..], r)) {
            path.truncate(start);
        }
    }
    if !path.is_empty() { paint(&path); }
}

/// Bézier segments stay within the convex hull of their control points.
/// Reject only when every point is outside the same side of the clip.
fn outside_clip(path: &[PathSeg], r: Rect) -> bool {
    let sides = |p: Point| {
        (p.x < r.x) as u8 | ((p.x > r.right()) as u8) << 1 |
            ((p.y < r.y) as u8) << 2 | ((p.y > r.bottom()) as u8) << 3
    };
    let mut common = 15;
    for segment in path {
        common &= match *segment {
            PathSeg::MoveTo(p) | PathSeg::LineTo(p) => sides(p),
            PathSeg::QuadTo(a, b) => sides(a) & sides(b),
            PathSeg::CubicTo(a, b, c) => sides(a) & sides(b) & sides(c),
            PathSeg::Close => continue,
            PathSeg::ArcTo { .. } => return false,
        };
        if common == 0 { return false; }
    }
    true
}

/// Marks a stripe bitmap in a glyph key's subpixel byte.
const LCD: u8 = 0x40;

/// Rasterize (cached in the shared store) a glyph: from its outline, grid
/// fitted when `hinted`, else with fontdue.
pub(crate) fn rasterize_key<A: FaceAccess + ?Sized>(a: &A, font: FontId, glyph: u16, size: f32, quarter: u8, hinted: bool) -> Arc<GlyphBitmap> {
    let face_idx = a.resolve(font.0);
    let key = (face_idx, glyph, (size * 4.0).round().max(0.0) as u32, quarter | if hinted { 0 } else { 0x80 });
    if let Some(b) = a.store().bitmaps.get(&key) {
        return b;
    }
    let bitmap = if glyph == ZERO_WIDTH_GLYPH || size <= 0.0 {
        GlyphBitmap { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() }
    } else if let Some(b) = rasterize_outline(a, face_idx, glyph, size, quarter, hinted) {
        // Subpixel variants are rasterized from the shifted outline, as
        // Skia does: the same glyph renders the same at any position.
        b
    } else {
        let (m, coverage) = a.parsed(face_idx).rasterize(glyph, size);
        let base = GlyphBitmap { width: m.width as u32, height: m.height as u32, left: m.xmin, top: m.ymin + m.height as i32, coverage };
        let q = quarter & 3;
        let grey = if q == 0 || base.is_empty() { base } else { shift_coverage(&base, q as f32 / 4.0) };
        if quarter & LCD != 0 { crate::host_text::grey_as_stripes(&grey) } else { grey }
    };
    let rc = Arc::new(bitmap);
    a.store().bitmaps.insert(key, Arc::clone(&rc));
    rc
}

/// Rasterize a glyph from its outline (None: no outline data, use
/// fontdue). Glyphs without contours give an empty bitmap.
fn rasterize_outline<A: FaceAccess + ?Sized>(a: &A, face_idx: usize, glyph: u16, size: f32, quarter: u8, hinted: bool) -> Option<GlyphBitmap> {
    let hf = a.hint(face_idx)?;
    // (No outline: fontdue renders the glyph, glyph 0 for bad ids.)
    let fitted = hf.fitted(glyph, size, hinted)?;
    let wide = if quarter & LCD != 0 { 3.0 } else { 1.0 };
    let r = crate::glyph_raster::rasterize_wide(&fitted.cmds, size / hf.upem, wide, (quarter & 3) as f32 / 4.0, &fitted.knots);
    if quarter & LCD != 0 {
        return Some(crate::host_text::stripe_bitmap(&r));
    }
    Some(GlyphBitmap { width: r.width, height: r.height, left: r.left, top: r.top, coverage: r.coverage })
}

/// The color rendering of `glyph` at `size`, if its face has one (cached
/// in the shared store).
pub(crate) fn color_glyph<A: FaceAccess + ?Sized>(a: &A, font: FontId, glyph: u16, size: f32) -> Option<Arc<ColorGlyph>> {
    let idx = a.resolve(font.0);
    if !a.has_color(idx) || glyph == ZERO_WIDTH_GLYPH {
        return None;
    }
    let key = (idx, glyph, (size * 4.0).round() as u32);
    if let Some(c) = a.store().colors.get(&key) {
        return c;
    }
    let made = crate::color_glyph::make_color_glyph(a, idx, glyph, size).map(Arc::new);
    a.store().colors.insert(key, made.clone());
    made
}

/// Everything about one face a raster thread reads.
pub(crate) struct RasterFace {
    resolved: usize,
    parsed: Arc<ParsedFace>,
    hint: Option<Arc<HintFace>>,
    bytes: Option<FaceBytes>,
    has_color: bool,
    overrides: Option<MetricOverrides>,
}

/// A shaped text and how it was asked for.
struct RunEntry {
    /// Length of the bidi override prefix left out of `run`.
    skip: usize,
    run: ShapedRun,
}

/// Text key: (font, feature set, text with its bidi prefix).
type Runs = FxHashMap<(usize, u8), FxHashMap<Box<str>, Arc<RunEntry>>>;

/// The immutable font snapshot of one paint: see the module docs. `Send +
/// Sync`: share it by reference between raster threads.
pub struct RasterFonts {
    store: Arc<GlyphStore>,
    faces: FxHashMap<usize, Arc<RasterFace>>,
    runs: Runs,
    misses: AtomicUsize,
}

impl RasterFonts {
    /// Lookups of text or faces the snapshot was not prepared for (a bug in
    /// the preparation: drawn with the primary face only).
    pub fn misses(&self) -> usize {
        self.misses.load(Ordering::Relaxed)
    }

    /// Distinct shaped texts held.
    pub fn run_count(&self) -> usize {
        self.runs.values().map(|m| m.len()).sum()
    }

    fn face_entry(&self, idx: usize) -> &Arc<RasterFace> {
        match self.faces.get(&idx) {
            Some(f) => f,
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                &self.faces[&SANS]
            }
        }
    }

    /// The only face-less case: text the snapshot lacks. Glyphs of the
    /// primary face, advances without kerning.
    fn fallback_run(&self, font: FontId, text: &str) -> ShapedRun {
        let face = self.face_entry(font.0);
        let upem = face.parsed.metrics.units_per_em();
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let glyphs = chars
            .iter()
            .enumerate()
            .map(|(k, &(byte, ch))| {
                let glyph = face.parsed.metrics.lookup_glyph_index(ch);
                let adv = face.parsed.metrics.metrics_indexed(glyph, upem).advance_width;
                let ends_cluster = chars.get(k + 1).is_none_or(|n| !crate::font::is_combining(n.1));
                PlainGlyph { glyph, kern: None, adv, spaced: !crate::font::is_zero_width(ch) && ends_cluster, byte }
            })
            .collect();
        ShapedRun { segs: vec![RunSeg::Plain { face: face.resolved, upem, glyphs }] }
    }
}

impl FaceAccess for RasterFonts {
    fn store(&self) -> &GlyphStore {
        &self.store
    }
    fn resolve(&self, idx: usize) -> usize {
        self.face_entry(idx).resolved
    }
    fn parsed(&self, idx: usize) -> Arc<ParsedFace> {
        self.face_entry(idx).parsed.clone()
    }
    fn hint(&self, idx: usize) -> Option<Arc<HintFace>> {
        self.face_entry(idx).hint.clone()
    }
    fn bytes(&self, idx: usize) -> Option<FaceBytes> {
        self.face_entry(idx).bytes.clone()
    }
    fn has_color(&self, idx: usize) -> bool {
        self.face_entry(idx).has_color
    }
}

impl TextRaster for RasterFonts {
    fn append_glyph_path(&self, path: &mut Vec<PathSeg>, glyph: &ShapedGlyph, size: f32, origin: Point, limit: usize) -> bool {
        glyph_path(self, path, glyph, size, origin, limit)
    }
    fn shape(&self, font: FontId, size: f32, text: &str, letter_spacing: f32) -> Vec<ShapedGlyph> {
        let features = ShapeFeatures { no_ligatures: letter_spacing.abs() > 0.001, no_kerning: false };
        let found = self.runs.get(&(font.0, features.key())).and_then(|m| m.get(text));
        match found {
            Some(e) => {
                let mut out = e.run.position(size, letter_spacing);
                if e.skip > 0 {
                    for g in &mut out {
                        g.byte_index += e.skip;
                    }
                }
                out
            }
            None => {
                self.misses.fetch_add(1, Ordering::Relaxed);
                let (_, skip) = bidi_override_prefix(text);
                let mut out = self.fallback_run(font, &text[skip..]).position(size, letter_spacing);
                for g in &mut out {
                    g.byte_index += skip;
                }
                out
            }
        }
    }
    fn rasterize(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        self.rasterize_subpixel(font, glyph, size, 0)
    }
    fn rasterize_unhinted(&self, font: FontId, glyph: u16, size: f32) -> Arc<GlyphBitmap> {
        rasterize_key(self, font, glyph, size, 0, false)
    }
    fn rasterize_subpixel(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap> {
        rasterize_key(self, font, glyph, size, quarter % 4, true)
    }
    fn rasterize_lcd(&self, font: FontId, glyph: u16, size: f32, quarter: u8) -> Arc<GlyphBitmap> {
        rasterize_key(self, font, glyph, size, quarter % 4 | LCD, true)
    }
    fn color_glyph(&self, font: FontId, glyph: u16, size: f32) -> Option<Arc<ColorGlyph>> {
        color_glyph(self, font, glyph, size)
    }
    fn metrics(&self, font: FontId, size: f32) -> LineMetrics {
        let f = self.face_entry(font.0);
        line_metrics_of(&f.parsed, f.overrides, size)
    }
}

/// Collects what a paint needs on the thread that owns the context, then
/// freezes it into a [`RasterFonts`].
pub struct RasterFontsBuilder<'a> {
    fc: &'a FontContext,
    faces: FxHashMap<usize, Arc<RasterFace>>,
    runs: Runs,
}

impl FontContext {
    /// Start a snapshot of the fonts for one paint (see [`RasterFonts`]).
    pub fn raster_fonts_builder(&self) -> RasterFontsBuilder<'_> {
        let mut b = RasterFontsBuilder { fc: self, faces: FxHashMap::default(), runs: FxHashMap::default() };
        b.ensure_face(SANS);
        b
    }
}

impl RasterFontsBuilder<'_> {
    /// Load `idx` (and what it resolves to) into the face table.
    fn ensure_face(&mut self, idx: usize) {
        if self.faces.contains_key(&idx) {
            return;
        }
        let fc = self.fc;
        let resolved = fc.resolve_index(idx);
        let overrides = fc.metric_overrides(idx);
        if resolved != idx {
            self.ensure_face(resolved);
            let base = self.faces[&resolved].clone();
            let entry = RasterFace { resolved, parsed: base.parsed.clone(), hint: base.hint.clone(), bytes: base.bytes.clone(), has_color: base.has_color, overrides };
            self.faces.insert(idx, Arc::new(entry));
            return;
        }
        let entry = RasterFace { resolved, parsed: fc.face(idx), hint: fc.hint_face(idx), bytes: fc.face_bytes(idx), has_color: fc.has_color_tables(idx), overrides };
        self.faces.insert(idx, Arc::new(entry));
    }

    /// Shape `text` for [`TextRaster::shape`] at any size with `letter_spacing`
    /// (zero, or either ligature setting: the setting depends on the device
    /// scale the painter multiplies the spacing by).
    pub fn add_text(&mut self, font: FontId, text: &str, letter_spacing: f32) {
        let variants: &[bool] = if letter_spacing == 0.0 { &[false] } else { &[false, true] };
        for &no_ligatures in variants {
            let features = ShapeFeatures { no_ligatures, no_kerning: false };
            let key = (font.0, features.key());
            if self.runs.get(&key).is_some_and(|m| m.contains_key(text)) {
                continue;
            }
            let (forced, skip) = bidi_override_prefix(text);
            let run = self.fc.shape_run(font, &text[skip..], features, forced);
            self.ensure_face(font.0);
            for seg in &run.segs {
                let face = match seg {
                    RunSeg::Special { primary, .. } => *primary,
                    RunSeg::Units { face, .. } | RunSeg::Plain { face, .. } => *face,
                };
                self.ensure_face(face);
            }
            self.runs.entry(key).or_default().insert(Box::from(text), Arc::new(RunEntry { skip, run }));
        }
    }

    /// Make sure `font`'s own metrics and glyphs are available (for text
    /// painted without a shaped run).
    pub fn add_face(&mut self, font: FontId) {
        self.ensure_face(font.0);
    }

    pub fn finish(self) -> RasterFonts {
        RasterFonts { store: self.fc.store.clone(), faces: self.faces, runs: self.runs, misses: AtomicUsize::new(0) }
    }
}
