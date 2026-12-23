//! Text as the host system draws it: its fonts for the generic families, its
//! colour-stripe (ClearType) smoothing and its contrast. All of it is off
//! until the application turns it on, so that tests and the other systems
//! keep the same pixels everywhere.

use crate::canvas::Color;
use crate::font::GlyphBitmap;
use crate::glyph_raster::Raster;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::OnceLock;

static FONTS: AtomicBool = AtomicBool::new(false);
static STRIPES: AtomicU8 = AtomicU8::new(0);

/// The order of a pixel's colour stripes on the display.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stripes {
    None,
    Rgb,
    Bgr,
}

/// Use the host's fonts and text contrast, and smooth text over opaque
/// ground (see [`crate::Canvas::lcd`]) along `stripes`.
pub fn enable(stripes: Stripes) {
    STRIPES.store(stripes as u8, Relaxed);
    FONTS.store(true, Relaxed);
}

pub fn enabled() -> bool {
    FONTS.load(Relaxed)
}

pub fn stripes() -> Stripes {
    match STRIPES.load(Relaxed) {
        1 => Stripes::Rgb,
        2 => Stripes::Bgr,
        _ => Stripes::None,
    }
}

const LEVELS: usize = 8;

/// What Windows makes of a glyph's coverage before it blends the text: more
/// contrast for dark text, then a correction for a display gamma of 1.8. The
/// formula is DirectWrite's; the tables are for `LEVELS` steps of the text's
/// lightness and of one colour channel.
fn tables() -> &'static [[u8; 256]] {
    static T: OnceLock<Vec<[u8; 256]>> = OnceLock::new();
    T.get_or_init(|| {
        let contrast: f32 = std::env::var("RH_TEXT_CONTRAST").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
        const G: [f32; 4] = [0.149_218, -0.898_103, 1.487_498, -0.325_942];
        let mut all = Vec::with_capacity(LEVELS * LEVELS);
        for light in 0..LEVELS {
            let light = light as f32 / (LEVELS - 1) as f32;
            let k = contrast * (3.0 - 4.0 * light).clamp(0.0, 1.0);
            for f in 0..LEVELS {
                let f = f as f32 / (LEVELS - 1) as f32;
                all.push(std::array::from_fn(|i| {
                    let a = i as f32 / 255.0;
                    let a = a * (k + 1.0) / (a * k + 1.0);
                    let a = a + a * (1.0 - a) * ((G[0] * f + G[1]) * a + (G[2] * f + G[3]));
                    (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
                }));
            }
        }
        all
    })
}

fn level(v: u32) -> usize {
    ((v * (LEVELS as u32 - 1) + 127) / 255) as usize
}

/// The tables for red, green and blue of text in `c`.
pub fn channel_tables(c: Color) -> [&'static [u8; 256]; 3] {
    let t = tables();
    let light = level((c.r as u32 * 30 + c.g as u32 * 59 + c.b as u32 * 11) / 100) * LEVELS;
    [c.r, c.g, c.b].map(|v| &t[light + level(v as u32)])
}

/// The table for text in `c` smoothed in greys.
pub fn grey_table(c: Color) -> &'static [u8; 256] {
    let l = level((c.r as u32 * 30 + c.g as u32 * 59 + c.b as u32 * 11) / 100);
    &tables()[l * LEVELS + l]
}

/// Coverage of the three stripes of each pixel (`r`, `g`, `b` bytes) from a
/// raster three times as wide, spread over five stripes so that no letter
/// shows a coloured edge.
pub(crate) fn stripe_bitmap(r: &Raster) -> GlyphBitmap {
    const TAPS: [u32; 5] = [8, 77, 86, 77, 8];
    if r.width == 0 || r.height == 0 {
        return GlyphBitmap { width: 0, height: 0, left: 0, top: 0, coverage: Vec::new() };
    }
    let left = (r.left - 2).div_euclid(3);
    let right = (r.left + r.width as i32 + 2 + 2).div_euclid(3);
    let w = (right - left) as usize;
    let at = (r.left - left * 3) as usize;
    let mut line = vec![0u8; w * 3 + 4];
    let mut coverage = Vec::with_capacity(w * 3 * r.height as usize);
    for row in r.coverage.chunks_exact(r.width as usize) {
        line.fill(0);
        line[at + 2..at + 2 + row.len()].copy_from_slice(row);
        coverage.extend(line.windows(5).map(|v| (v.iter().zip(TAPS).map(|(&c, t)| c as u32 * t).sum::<u32>() >> 8) as u8));
    }
    GlyphBitmap { width: w as u32, height: r.height, left, top: r.top, coverage }
}

/// Grey coverage in the layout of [`stripe_bitmap`] (glyphs without an outline).
pub(crate) fn grey_as_stripes(b: &GlyphBitmap) -> GlyphBitmap {
    GlyphBitmap { coverage: b.coverage.iter().flat_map(|&c| [c; 3]).collect(), ..*b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stripes_keep_the_ink_and_its_place() {
        // One whole pixel of ink at x = 4: its coverage stays 255 in total.
        let r = Raster { width: 3, height: 1, left: 12, top: 1, coverage: vec![255; 3] };
        let b = stripe_bitmap(&r);
        assert_eq!((b.left, b.width, b.height, b.top), (3, 3, 1, 1));
        let sum: u32 = b.coverage.iter().map(|&c| c as u32).sum();
        assert!((sum as i32 - 765).abs() < 12, "{sum}");
        assert!(b.coverage[4] >= 238, "{:?}", b.coverage);
        assert_eq!((b.coverage[0], b.coverage[8]), (0, 0));
        // Any position: symmetric taps, nothing cut off.
        for left in -7..7 {
            let b = stripe_bitmap(&Raster { width: 2, height: 1, left, top: 0, coverage: vec![255; 2] });
            let sum: u32 = b.coverage.iter().map(|&c| c as u32).sum();
            assert!((sum as i32 - 510).abs() < 12, "{left}: {sum}");
        }
    }

    #[test]
    fn contrast_tables_are_monotonic_and_keep_the_ends() {
        for t in tables() {
            assert_eq!((t[0], t[255]), (0, 255));
            assert!(t.windows(2).all(|w| w[0] <= w[1]));
        }
    }
}
