//! Constant, full-width rows in bounded fixed layers. Keep the colour in
//! premultiplied form so composition matches the original raster exactly.

use super::{Canvas, LayerMotion, PageLayer, RasterForeground, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SolidBand {
    top: u32,
    rows: u32,
    width: u32,
    color: u32,
}

/// Bound the work for the whole frame separately from its storage. Never
/// allocate a raster of the expanded dimensions on the receiving side.
#[derive(Default)]
pub struct SolidBudget {
    count: usize,
    pixels: u32,
}

impl SolidBudget {
    pub const MAX_BANDS: usize = 64;

    pub fn charge(&mut self, band: SolidBand) -> Option<()> {
        let pixels = self.pixels.checked_add(band.width.checked_mul(band.rows)?)?;
        if self.count >= Self::MAX_BANDS || pixels > 4 * 1024 * 1024 { return None; }
        self.count += 1;
        self.pixels = pixels;
        Some(())
    }
}

impl SolidBand {
    pub const BYTES: usize = 16;

    pub fn new(top: u32, rows: u32, width: u32, color: u32) -> Option<Self> {
        let alpha = color >> 24;
        if rows == 0 || top.checked_add(rows)? > 16384 || width == 0 || width > 16384 || alpha == 0
            || [0, 8, 16].into_iter().any(|shift| (color >> shift) & 255 > alpha) {
            return None;
        }
        Some(Self { top, rows, width, color })
    }

    pub fn parts(self) -> (u32, u32, u32, u32) {
        (self.top, self.rows, self.width, self.color)
    }

    pub(super) fn uniform(bounds: Rect, band: &RasterForeground) -> Option<Self> {
        if bounds.h < 16.0 { return None; }
        let color = *band.pixels.first()?;
        if !band.pixels.iter().all(|&p| p == color) { return None; }
        Self::new(bounds.y as u32, bounds.h as u32, bounds.w as u32, color)
    }

    pub(super) fn paint(self, dst: &mut Canvas, area: Rect, at: (f32, f32)) {
        let rect = Rect::new(at.0, at.1 + self.top as f32, self.width as f32, self.rows as f32);
        let clip = rect.intersect(&area).intersect(&Rect::new(0.0, 0.0, dst.width as f32, dst.height as f32));
        if clip.is_empty() { return; }
        let (left, right) = (clip.x as usize, (clip.right() as usize).min(dst.width as usize));
        if left >= right { return; }
        let rgb = self.color & 0x00ff_ffff;
        let inv = 255 - (self.color >> 24);
        for y in clip.y as usize..(clip.bottom() as usize).min(dst.height as usize) {
            let start = y * dst.width as usize;
            let row = &mut dst.data[start + left..start + right];
            if inv == 0 {
                row.fill(rgb);
            } else {
                // Scale red and blue in parallel in two 16-bit lanes.
                // For n <= 255², (n + 128 + ((n + 128) >> 8)) >> 8
                // equals (n + 127) / 255. Premultiplication guarantees
                // adding the source cannot carry into another channel.
                for p in row {
                    const RB: u32 = 0x00ff_00ff;
                    let rb = (*p & RB) * inv + 0x0080_0080;
                    let g = ((*p >> 8) & 255) * inv + 128;
                    let rb = ((rb + ((rb >> 8) & RB)) >> 8) & RB;
                    let g = (g + (g >> 8)) & 0x0000_ff00;
                    *p = rgb + (rb | g);
                }
            }
        }
    }
}

impl PageLayer {
    pub fn solid_bands(&self) -> &[SolidBand] {
        &self.solids
    }

    /// Only a viewport-fixed layer may carry compact rows. Validate the
    /// two sorted lists together so their painting order is immaterial.
    pub fn with_solids(mut self, solids: Vec<SolidBand>) -> Option<Self> {
        if solids.is_empty() { return Some(self); }
        if self.motion != LayerMotion::Fixed || !self.solids.is_empty() || solids.len() > SolidBudget::MAX_BANDS {
            return None;
        }
        let width = solids[0].width;
        let mut next = 0;
        let mut raster = self.bands.iter().peekable();
        let mut compact = solids.iter().peekable();
        while raster.peek().is_some() || compact.peek().is_some() {
            let top = raster.peek().map_or(f32::INFINITY, |(r, _)| r.y);
            let (y, bottom) = if let Some(band) = compact.next_if(|b| (b.top as f32) < top) {
                if band.width != width { return None; }
                (band.top, band.top + band.rows)
            } else {
                let (r, _) = raster.next()?;
                if r.x != 0.0 || r.w != width as f32 || r.y < 0.0 || r.y.fract() != 0.0 || r.bottom() > 16384.0 {
                    return None;
                }
                (r.y as u32, r.bottom() as u32)
            };
            if y < next { return None; }
            next = bottom;
        }
        self.solids = solids;
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::display_list::DisplayItem;
    use rabbithole_gfx::{Color, FontContext};

    #[test]
    fn uniform_rows_match_the_raster_for_every_alpha_and_clipped_positions() {
        let area = Rect::new(1.0, 0.0, 256.0, 6.0);
        for a in 1..=255 {
            let color = a << 24 | a << 16 | (a / 2) << 8 | (a / 4);
            let solid = SolidBand::new(1, 4, 256, color).unwrap();
            let raster = RasterForeground::from_parts(256, vec![color; 256 * 4]).unwrap();
            for (x, y) in [(-9., -2.), (1., 0.), (3., 2.)] {
                let mut expected = Canvas::new(259, 6);
                for (i, p) in expected.data.iter_mut().enumerate() {
                    *p = ((i & 255) * 0x010101) as u32;
                }
                let mut actual = Canvas::new(259, 6);
                actual.data.copy_from_slice(&expected.data);
                raster.paint(&mut expected, Rect::new(x, y + 1., 256., 4.), area);
                solid.paint(&mut actual, area, (x, y));
                assert!(expected.data == actual.data, "alpha {a}, offset {x},{y}");
            }
        }
    }

    #[test]
    fn a_final_strip_can_use_raster_space_after_the_fill_area_limit() {
        let fonts = FontContext::new();
        let list = [
            DisplayItem::PushFixed,
            DisplayItem::Rect { rect: Rect::new(0., 0., 2048., 2112.), color: Color::WHITE, radius: 0. },
            DisplayItem::PopFixed,
        ];
        let limit = 16 * SolidBand::BYTES + 64 * 2048 * 4;
        let layer = PageLayer::fixed_bounded(&list, 2048, 2112, 1., &fonts, limit).unwrap();
        assert_eq!(layer.solid_bands().iter().map(|b| b.rows * b.width).sum::<u32>(), 4 * 1024 * 1024);
        assert_eq!(layer.band_list().len(), 1);
        assert_eq!(layer.approx_bytes(), limit);
        assert!(PageLayer::fixed_bounded(&list, 2048, 2112, 1., &fonts, limit - 1).is_none());
    }

    #[test]
    fn translucent_fixed_layer_with_controls_keeps_detail_and_bounds_storage() {
        let fonts = FontContext::new();
        let (w, h) = (600, 1140);
        let list = [
            DisplayItem::PushFixed,
            DisplayItem::Rect { rect: Rect::new(0., 0., 400., 760.), color: Color::rgba(24, 35, 86, 102), radius: 0. },
            DisplayItem::Rect { rect: Rect::new(22., 688., 124., 36.), color: Color::WHITE, radius: 3. },
            DisplayItem::PopFixed,
        ];
        let full = PageLayer::fixed(&list, w, h, 1.5, &fonts);
        let compact = PageLayer::fixed_bounded(&list, w, h, 1.5, &fonts, 1 << 20).unwrap();
        assert!(!compact.solid_bands().is_empty() && !compact.band_list().is_empty());
        assert!(compact.approx_bytes() < full.approx_bytes() / 3);
        assert!(PageLayer::fixed_bounded(&list, w, h, 1.5, &fonts, compact.approx_bytes() - 1).is_none());
        let render = |layer: &PageLayer| {
            let mut canvas = Canvas::new(w, h);
            for (i, p) in canvas.data.iter_mut().enumerate() {
                *p = (i as u32).wrapping_mul(1234567) & 0x00ff_ffff;
            }
            layer.paint(&mut canvas, Rect::new(0., 16., 600., 1100.), (0., 8.));
            canvas.data
        };
        assert!(render(&compact) == render(&full));
    }
}
