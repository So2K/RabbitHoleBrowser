//! What the compositor needs from a GPU API. `gl.rs` implements it with
//! OpenGL ES 3 / OpenGL through `glow`; tests use a recording fake.

/// A texture owned by a backend.
pub type TextureId = u32;

/// Integer rectangle in device px.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    /// Corners in the order a [`Quad`] wants them (top-left, top-right,
    /// bottom-left, bottom-right).
    pub fn corners(&self) -> [[f32; 2]; 4] {
        let (x0, y0, x1, y1) = (self.x as f32, self.y as f32, self.right() as f32, self.bottom() as f32);
        [[x0, y0], [x1, y0], [x0, y1], [x1, y1]]
    }
}

/// A textured quad. Textures hold the software rasterizer's `u32` pixels
/// (`0xAARRGGBB`, premultiplied; the page canvas has no alpha and is drawn
/// with `opaque`); the shader puts the channels right.
#[derive(Debug, Clone, Copy)]
pub struct Quad {
    pub texture: TextureId,
    /// The part of the texture the quad shows, in texels; `None` is all of
    /// it. Sampling never leaves this rectangle.
    pub src: Option<IRect>,
    /// Top-left, top-right, bottom-left, bottom-right in device px (origin
    /// at the top-left of the target). Not necessarily a rectangle.
    pub corners: [[f32; 2]; 4],
    /// Multiplies every channel (source-over of premultiplied colour).
    pub opacity: f32,
    /// Ignore the texture's alpha.
    pub opaque: bool,
    /// Bilinear filtering (scaled or rotated layers); whole-pixel placements
    /// use nearest and stay exact.
    pub smooth: bool,
}

/// Draw calls and texture binds since the last [`Backend::take_counts`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawCounts {
    pub binds: u32,
    pub draws: u32,
}

pub trait Backend {
    /// Largest texture edge.
    fn max_texture_size(&self) -> u32;
    /// A `w` x `h` texture with undefined contents.
    fn create_texture(&mut self, w: u32, h: u32) -> Result<TextureId, String>;
    /// Replace the `w` x `h` rectangle at (`x`, `y`) of `tex` with rows of
    /// `pixels` (`stride` pixels apart; `pixels` starts at the rectangle's
    /// first pixel).
    fn upload(&mut self, tex: TextureId, x: u32, y: u32, w: u32, h: u32, pixels: &[u32], stride: usize);
    fn delete_texture(&mut self, tex: TextureId);
    /// Start a frame on a `width` x `height` target, cleared to `clear`
    /// (premultiplied RGBA).
    fn begin_frame(&mut self, width: u32, height: u32, clear: [f32; 4]);
    /// Restrict drawing to `rect` (device px).
    fn set_scissor(&mut self, rect: Option<IRect>);
    /// Source-over of a premultiplied colour.
    fn fill(&mut self, rect: IRect, rgba: [f32; 4]);
    fn draw(&mut self, quad: &Quad);
    /// An error that ends the presenter (out of memory, context lost).
    fn check_error(&mut self) -> Result<(), String>;
    fn take_counts(&mut self) -> DrawCounts;
}
