//! Small CPU-rendered textures of the UI the GPU draws over the page: the
//! scrollbar thumb, an anti-aliased rounded rectangle. Rendered once per
//! size and colour with the canvas' own rounded-rect fill over black and over
//! white, which recovers its alpha (the technique of the layer rasters), as
//! premultiplied ARGB.

use rabbithole_engine::gfx::{Canvas, Color, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Part {
    /// All of a `w` x `h` rounded rectangle.
    Whole,
    /// The upper half (`h / 2` rows) of a `w` x `h` one.
    Top,
    /// The lower half.
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SpriteKey {
    pub w: u16,
    pub h: u16,
    /// `r << 24 | g << 16 | b << 8 | a`.
    pub rgba: u32,
    pub part: Part,
}

impl SpriteKey {
    pub fn new(w: i32, h: i32, c: Color, part: Part) -> SpriteKey {
        let rgba = (c.r as u32) << 24 | (c.g as u32) << 16 | (c.b as u32) << 8 | c.a as u32;
        SpriteKey { w: w.clamp(0, 65535) as u16, h: h.clamp(0, 65535) as u16, rgba, part }
    }

    fn color(&self) -> Color {
        Color::rgba((self.rgba >> 24) as u8, (self.rgba >> 16) as u8, (self.rgba >> 8) as u8, self.rgba as u8)
    }

    /// Size of the texture.
    pub fn size(&self) -> (u32, u32) {
        match self.part {
            Part::Whole => (self.w as u32, self.h as u32),
            Part::Top | Part::Bottom => (self.w as u32, self.h as u32 / 2),
        }
    }
}

/// The premultiplied colour of the straight part of a thumb.
pub fn straight_colour(_w: i32, c: Color) -> u32 {
    let a = c.a as u32;
    let p = |v: u8| (v as u32 * a + 127) / 255;
    a << 24 | p(c.r) << 16 | p(c.g) << 8 | p(c.b)
}

/// Premultiplied ARGB pixels of the sprite, `size()` large.
pub fn render(key: SpriteKey) -> Vec<u32> {
    let (w, h) = (key.w as u32, key.h as u32);
    let color = key.color();
    let draw = |bg: Color| {
        let mut canvas = Canvas::new(w, h);
        canvas.clear(bg);
        canvas.fill_rounded_rect(Rect::new(0.0, 0.0, w as f32, h as f32), w as f32 / 2.0, color);
        canvas.data
    };
    let (black, white) = (draw(Color::BLACK), draw(Color::WHITE));
    let (sw, sh) = key.size();
    let rows = match key.part {
        Part::Whole | Part::Top => 0..sh,
        Part::Bottom => sh..h,
    };
    let mut out = Vec::with_capacity((sw * sh) as usize);
    for y in rows {
        for x in 0..w {
            let i = (y * w + x) as usize;
            out.push(recover(black[i], white[i]));
        }
    }
    out
}

/// The premultiplied pixel that gives `black` over black and `white` over
/// white (the channels' differences say how much of the backdrop shows).
fn recover(black: u32, white: u32) -> u32 {
    let channel = |p: u32, shift: u32| (p >> shift) & 255;
    // The backdrop shows 255 - alpha of its own value in every channel.
    let trans = (0..3).map(|i| channel(white, i * 8).saturating_sub(channel(black, i * 8))).max().unwrap_or(0);
    let alpha = 255 - trans.min(255);
    // Over black the result is the premultiplied colour itself.
    alpha << 24 | (black & 0xff_ffff)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thumb_is_round_and_translucent() {
        let c = Color::rgba(0, 0, 0, 80);
        let px = render(SpriteKey::new(12, 40, c, Part::Whole));
        assert_eq!(px.len(), 12 * 40);
        // Corner transparent, middle at the colour's alpha.
        assert_eq!(px[0] >> 24, 0);
        let mid = px[20 * 12 + 6];
        assert_eq!(mid >> 24, 80);
        assert_eq!(mid & 0xff_ffff, 0);
        // The halves put together are the whole.
        let top = render(SpriteKey::new(12, 40, c, Part::Top));
        let bottom = render(SpriteKey::new(12, 40, c, Part::Bottom));
        assert_eq!([top, bottom].concat(), px);
    }

    #[test]
    fn straight_colour_is_premultiplied() {
        let c = Color::rgba(0x80, 0x80, 0x80, 140);
        let p = straight_colour(10, c);
        assert_eq!(p >> 24, 140);
        assert_eq!((p >> 16) & 255, (0x80 * 140 + 127) / 255);
    }
}
