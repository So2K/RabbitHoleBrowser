//! Preparing fonts for painting from several threads: walks the display
//! items a paint will draw and shapes every text it will draw, the way
//! `paint_item` asks for it, on the thread that owns the `FontContext`. The
//! raster threads then paint with the resulting `RasterFonts` and never
//! shape, select or load a font. Text drawn is decided in `paint_item`;
//! this walk shares its helpers (`word_pieces`, `text_runs`) and, when in
//! doubt, prepares more than paint draws (a missing text only costs a miss,
//! counted by `RasterFonts::misses`).

use super::{is_translation, word_pieces};
use crate::display_list::DisplayItem;
use rabbithole_gfx::{FontContext, FontId, RasterFonts, RasterFontsBuilder, Rect};

/// The fonts for painting `items` with `paint_items(items, .., scroll_x,
/// scroll_y, view, fixed_origin)`.
pub fn prepare_raster_fonts(items: &[DisplayItem], fonts: &FontContext, scroll_x: f32, scroll_y: f32, view: Rect, fixed_origin: (f32, f32)) -> RasterFonts {
    let mut b = fonts.raster_fonts_builder();
    let mut w = Walk { dx: -scroll_x, dy: -scroll_y, frames: Vec::new(), uncull: 0, fixed_saved: None, fixed_origin, view };
    for item in items {
        w.item(item, &mut b);
    }
    b.finish()
}

struct Walk {
    dx: f32,
    dy: f32,
    /// Per open transform: the translation, or None for a canvas matrix.
    frames: Vec<Option<(f32, f32)>>,
    /// Open canvas matrices: culling against the device view is off inside.
    uncull: usize,
    fixed_saved: Option<(f32, f32)>,
    fixed_origin: (f32, f32),
    view: Rect,
}

impl Walk {
    fn item(&mut self, item: &DisplayItem, b: &mut RasterFontsBuilder) {
        match item {
            DisplayItem::PushTransform(m) => {
                if is_translation(m) {
                    self.dx += m[4];
                    self.dy += m[5];
                    self.frames.push(Some((m[4], m[5])));
                } else {
                    self.uncull += 1;
                    self.frames.push(None);
                }
            }
            DisplayItem::PopTransform => match self.frames.pop() {
                Some(Some((x, y))) => {
                    self.dx -= x;
                    self.dy -= y;
                }
                Some(None) => self.uncull -= 1,
                None => {}
            },
            DisplayItem::PushFixed => {
                self.fixed_saved = Some((self.dx, self.dy));
                self.dx = self.fixed_origin.0;
                self.dy = self.fixed_origin.1;
            }
            DisplayItem::PopFixed => {
                if let Some((x, y)) = self.fixed_saved.take() {
                    self.dx = x;
                    self.dy = y;
                }
            }
            DisplayItem::Filtered { items, .. } | DisplayItem::Blended { items, .. } | DisplayItem::Isolated { items, .. } | DisplayItem::LayerMask(items) => self.nested(items, b),
            DisplayItem::Transform3d(g) => self.nested(&g.items, b),
            DisplayItem::MaskComposite(layers) => {
                for (items, _, _) in layers {
                    self.nested(items, b);
                }
            }
            DisplayItem::Text { x, y, font, size, text, letter_spacing, word_spacing, shadows, stroke, small_caps, .. } => {
                let (px, py) = (x + self.dx, y + self.dy);
                // The cull `paint_item` applies, shadows included.
                if self.uncull == 0 && !super::text_in_view(px, py, *size, shadows, *stroke, self.view) {
                    return;
                }
                if *word_spacing != 0.0 {
                    // The whole run (to place the words), then each word.
                    b.add_text(*font, text, *letter_spacing);
                    for (start, end, _) in word_pieces(text) {
                        add_drawn_text(b, *font, &text[start..end], *letter_spacing, *small_caps);
                    }
                } else {
                    add_drawn_text(b, *font, text, *letter_spacing, *small_caps);
                }
            }
            _ => {}
        }
    }

    /// Items painted offscreen or in another coordinate space: everything
    /// they hold is prepared.
    fn nested(&mut self, items: &[DisplayItem], b: &mut RasterFontsBuilder) {
        self.uncull += 1;
        let (dx, dy, fs, frames) = (self.dx, self.dy, self.fixed_saved, self.frames.len());
        for it in items {
            self.item(it, b);
        }
        // Balance what the items left open.
        while self.frames.len() > frames {
            self.item(&DisplayItem::PopTransform, b);
        }
        self.dx = dx;
        self.dy = dy;
        self.fixed_saved = fs;
        self.uncull -= 1;
    }
}

/// A text painted by `draw_text_shadow` / `draw_text_ext` / `draw_text_basic`:
/// the text itself (shadows, plain and letter-spaced) and, in small caps, the
/// runs `draw_text_ext` shapes.
fn add_drawn_text(b: &mut RasterFontsBuilder, font: FontId, text: &str, letter_spacing: f32, small_caps: bool) {
    b.add_text(font, text, letter_spacing);
    if small_caps {
        for (run, _) in rabbithole_gfx::text_runs(text, true) {
            b.add_text(font, &run, letter_spacing);
        }
    }
}
