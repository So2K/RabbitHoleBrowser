//! Text in the host system's fonts, smoothed in greys. Off until the
//! application turns it on, so that tests and the other systems keep the
//! same pixels everywhere.

use crate::canvas::Color;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::OnceLock;

static ON: AtomicBool = AtomicBool::new(false);

/// Use the host's fonts for the generic families, its text weight, and
/// boxes on whole device pixels.
pub fn enable() {
    ON.store(true, Relaxed);
}

pub fn enabled() -> bool {
    ON.load(Relaxed)
}

/// Steps of a text colour's lightness that have a table of their own.
pub const LEVELS: usize = 8;
/// How much heavier dark text is drawn.
pub const CONTRAST: f32 = 1.0;

/// What a glyph's coverage becomes before the text is blended: more contrast
/// for dark text, whose thin strokes would otherwise fade into grey, then a
/// correction for a display gamma of 1.8 (the formula Direct2D uses).
fn tables() -> &'static [[u8; 256]; LEVELS] {
    static T: OnceLock<[[u8; 256]; LEVELS]> = OnceLock::new();
    T.get_or_init(|| {
        let contrast = std::env::var("RH_TEXT_CONTRAST").ok().and_then(|v| v.parse().ok()).unwrap_or(CONTRAST);
        std::array::from_fn(|l| {
            let f = l as f32 / (LEVELS - 1) as f32;
            let k = contrast * (3.0 - 4.0 * f).clamp(0.0, 1.0);
            std::array::from_fn(|i| {
                let a = i as f32 / 255.0;
                let a = a * (k + 1.0) / (a * k + 1.0);
                let a = a + a * (1.0 - a) * ((0.149_218 * f - 0.898_103) * a + (1.487_498 * f - 0.325_942));
                (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
            })
        })
    })
}

/// The table for text in `c`.
pub fn table(c: Color) -> &'static [u8; 256] {
    let light = (c.r as usize * 30 + c.g as usize * 59 + c.b as usize * 11) / 100;
    &tables()[(light * (LEVELS - 1) + 127) / 255]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_are_monotonic_and_keep_the_ends() {
        for t in tables() {
            assert_eq!((t[0], t[255]), (0, 255));
            assert!(t.windows(2).all(|w| w[0] <= w[1]));
        }
        assert!(table(Color::BLACK)[128] > table(Color::WHITE)[128] / 2);
    }
}
