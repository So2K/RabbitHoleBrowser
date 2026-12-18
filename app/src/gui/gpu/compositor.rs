//! The presenter API. A frame is a list of texture uploads (by key) and a
//! list of draws (quads with a transform, opacity and clip) over a cleared
//! target. The window canvas is the first user (one texture, one quad); tile
//! and layer compositing add more keys and draws without touching the GL
//! code.

use std::collections::HashMap;

use super::backend::{Backend, DrawCounts, IRect, Quad, TextureId};

/// Names a texture across frames (the window canvas, a tile, a layer).
pub type TextureKey = u64;

/// The window canvas texture.
pub const WINDOW_TEXTURE: TextureKey = 0;

/// Keys from here on are free for tiles and layers.
pub const FIRST_FREE_KEY: TextureKey = 1;

/// Write `rect` of the texture `key` (`size` texels) from `pixels`, which
/// start at the rectangle's first pixel and have `stride` pixels per row.
/// A texture that does not exist, or has another size, is (re)created
/// first; it then holds only this rectangle, so the caller covers all of
/// it (see [`Upload::whole`]).
#[derive(Debug, Clone, Copy)]
pub struct Upload<'a> {
    pub key: TextureKey,
    pub size: (u32, u32),
    pub rect: IRect,
    pub pixels: &'a [u32],
    pub stride: usize,
}

impl Upload<'_> {
    /// Does the upload cover the whole texture?
    pub fn whole(&self) -> bool {
        self.rect == IRect::new(0, 0, self.size.0 as i32, self.size.1 as i32)
    }
}

/// One textured quad.
#[derive(Debug, Clone, Copy)]
pub struct Draw {
    pub key: TextureKey,
    /// Where it goes in the target (top-left, top-right, bottom-left,
    /// bottom-right, device px).
    pub corners: [[f32; 2]; 4],
    /// The shown part of the texture; `None` is all of it.
    pub src: Option<IRect>,
    pub opacity: f32,
    pub opaque: bool,
    pub smooth: bool,
    /// Only draw inside this rectangle (device px).
    pub clip: Option<IRect>,
}

impl Draw {
    /// A whole texture placed 1:1 at `dst`, opaque, unclipped.
    pub fn opaque_rect(key: TextureKey, dst: IRect) -> Draw {
        Draw { key, corners: dst.corners(), src: None, opacity: 1.0, opaque: true, smooth: false, clip: None }
    }
}

/// One frame for the target.
#[derive(Debug, Default)]
pub struct Frame<'a> {
    pub size: (u32, u32),
    /// Premultiplied RGBA the target is cleared to.
    pub clear: [f32; 4],
    pub uploads: Vec<Upload<'a>>,
    /// Painted in order.
    pub draws: Vec<Draw>,
}

/// What a frame cost (counters for the measurements).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub uploaded_bytes: usize,
    pub uploads: u32,
    pub draws: u32,
    pub binds: u32,
    pub created: u32,
    /// An upload to a texture that had to be created covered only part of
    /// it: the contents are undefined and the caller must upload all of it.
    pub incomplete: bool,
}

struct Slot {
    id: TextureId,
    size: (u32, u32),
}

/// Textures by key, and the frame renderer.
pub struct Compositor<B: Backend> {
    pub backend: B,
    textures: HashMap<TextureKey, Slot>,
}

impl<B: Backend> Compositor<B> {
    pub fn new(backend: B) -> Compositor<B> {
        Compositor { backend, textures: HashMap::new() }
    }

    /// Does `key` exist with exactly this size?
    pub fn has_texture(&self, key: TextureKey, size: (u32, u32)) -> bool {
        self.textures.get(&key).is_some_and(|s| s.size == size)
    }

    /// The backend texture of `key`.
    pub fn texture_id(&self, key: TextureKey) -> Option<TextureId> {
        self.textures.get(&key).map(|s| s.id)
    }

    /// Delete the texture of `key`, if any.
    pub fn forget(&mut self, key: TextureKey) {
        if let Some(s) = self.textures.remove(&key) {
            self.backend.delete_texture(s.id);
        }
    }

    /// Delete every texture not in `keep` (tiles that left the window).
    pub fn retain(&mut self, mut keep: impl FnMut(TextureKey) -> bool) {
        let gone: Vec<TextureKey> = self.textures.keys().copied().filter(|k| !keep(*k)).collect();
        for k in gone {
            self.forget(k);
        }
    }

    /// See [`Backend::check_error`].
    pub fn backend_check(&mut self) -> Result<(), String> {
        self.backend.check_error()
    }

    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Returns whether the texture was created.
    fn ensure(&mut self, key: TextureKey, size: (u32, u32)) -> Result<bool, String> {
        if self.has_texture(key, size) {
            return Ok(false);
        }
        self.forget(key);
        let id = self.backend.create_texture(size.0, size.1)?;
        self.textures.insert(key, Slot { id, size });
        Ok(true)
    }

    /// Upload, clear and draw `frame`. The caller swaps buffers afterwards
    /// (after checking [`Backend::check_error`]).
    pub fn render(&mut self, frame: &Frame) -> Result<FrameStats, String> {
        let mut stats = FrameStats::default();
        for u in &frame.uploads {
            if u.rect.w <= 0 || u.rect.h <= 0 {
                continue;
            }
            if self.ensure(u.key, u.size)? {
                stats.created += 1;
                if !u.whole() {
                    stats.incomplete = true;
                }
            }
            let id = self.textures[&u.key].id;
            self.backend.upload(id, u.rect.x as u32, u.rect.y as u32, u.rect.w as u32, u.rect.h as u32, u.pixels, u.stride);
            stats.uploads += 1;
            stats.uploaded_bytes += u.rect.w as usize * u.rect.h as usize * 4;
        }
        self.backend.begin_frame(frame.size.0, frame.size.1, frame.clear);
        let mut clip = None;
        for d in &frame.draws {
            let Some(slot) = self.textures.get(&d.key) else { continue };
            if d.clip != clip {
                self.backend.set_scissor(d.clip);
                clip = d.clip;
            }
            self.backend.draw(&Quad { texture: slot.id, src: d.src, corners: d.corners, opacity: d.opacity, opaque: d.opaque, smooth: d.smooth });
        }
        if clip.is_some() {
            self.backend.set_scissor(None);
        }
        let DrawCounts { binds, draws } = self.backend.take_counts();
        stats.binds = binds;
        stats.draws = draws;
        Ok(stats)
    }
}

#[cfg(test)]
pub(super) mod fake {
    use super::*;

    /// Records what a frame did.
    #[derive(Default)]
    pub struct Fake {
        pub next: TextureId,
        pub log: Vec<String>,
        pub fail_create: bool,
        pub draws: u32,
    }

    impl Backend for Fake {
        fn max_texture_size(&self) -> u32 {
            4096
        }
        fn create_texture(&mut self, w: u32, h: u32) -> Result<TextureId, String> {
            if self.fail_create {
                return Err("no memory".into());
            }
            self.next += 1;
            self.log.push(format!("create {} {w}x{h}", self.next));
            Ok(self.next)
        }
        fn upload(&mut self, tex: TextureId, x: u32, y: u32, w: u32, h: u32, pixels: &[u32], stride: usize) {
            assert!(pixels.len() >= (h as usize - 1) * stride + w as usize, "upload reads outside its pixels");
            self.log.push(format!("upload {tex} {x},{y} {w}x{h} stride {stride}"));
        }
        fn delete_texture(&mut self, tex: TextureId) {
            self.log.push(format!("delete {tex}"));
        }
        fn begin_frame(&mut self, width: u32, height: u32, clear: [f32; 4]) {
            self.log.push(format!("begin {width}x{height} {clear:?}"));
        }
        fn set_scissor(&mut self, rect: Option<IRect>) {
            self.log.push(format!("scissor {rect:?}"));
        }
        fn fill(&mut self, rect: IRect, _: [f32; 4]) {
            self.log.push(format!("fill {rect:?}"));
        }
        fn draw(&mut self, q: &Quad) {
            self.draws += 1;
            self.log.push(format!("draw {} op={} opaque={}", q.texture, q.opacity, q.opaque));
        }
        fn check_error(&mut self) -> Result<(), String> {
            Ok(())
        }
        fn take_counts(&mut self) -> DrawCounts {
            let draws = std::mem::take(&mut self.draws);
            DrawCounts { binds: draws, draws }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    fn whole(key: TextureKey, w: u32, h: u32, pixels: &[u32]) -> Upload<'_> {
        Upload { key, size: (w, h), rect: IRect::new(0, 0, w as i32, h as i32), pixels, stride: w as usize }
    }

    #[test]
    fn the_first_frame_creates_uploads_and_draws() {
        let mut c = Compositor::new(Fake::default());
        let px = vec![0u32; 8];
        let f = Frame { size: (4, 2), clear: [0.0, 0.0, 0.0, 1.0], uploads: vec![whole(WINDOW_TEXTURE, 4, 2, &px)], draws: vec![Draw::opaque_rect(WINDOW_TEXTURE, IRect::new(0, 0, 4, 2))] };
        let s = c.render(&f).unwrap();
        assert_eq!((s.created, s.uploads, s.uploaded_bytes, s.draws), (1, 1, 32, 1));
        assert!(!s.incomplete);
        assert!(c.has_texture(WINDOW_TEXTURE, (4, 2)));
        assert!(!c.has_texture(WINDOW_TEXTURE, (4, 3)));
        let log = &c.backend.log;
        assert!(log[0].starts_with("create") && log[1].starts_with("upload") && log[2].starts_with("begin") && log[3].starts_with("draw"), "{log:?}");
    }

    #[test]
    fn a_partial_upload_keeps_the_texture_and_writes_only_its_rows() {
        let mut c = Compositor::new(Fake::default());
        let px = vec![0u32; 100 * 50];
        c.render(&Frame { size: (100, 50), uploads: vec![whole(WINDOW_TEXTURE, 100, 50, &px)], ..Default::default() }).unwrap();
        c.backend.log.clear();
        let part = Upload { key: WINDOW_TEXTURE, size: (100, 50), rect: IRect::new(10, 5, 20, 10), pixels: &px[5 * 100 + 10..], stride: 100 };
        let s = c.render(&Frame { size: (100, 50), uploads: vec![part], ..Default::default() }).unwrap();
        assert_eq!((s.created, s.uploaded_bytes), (0, 20 * 10 * 4));
        assert_eq!(c.backend.log[0], "upload 1 10,5 20x10 stride 100");
    }

    #[test]
    fn a_new_size_recreates_the_texture_and_a_partial_upload_to_it_is_reported() {
        let mut c = Compositor::new(Fake::default());
        let px = vec![0u32; 6 * 6];
        c.render(&Frame { size: (4, 4), uploads: vec![whole(WINDOW_TEXTURE, 4, 4, &px)], ..Default::default() }).unwrap();
        let part = Upload { key: WINDOW_TEXTURE, size: (6, 6), rect: IRect::new(0, 0, 2, 2), pixels: &px, stride: 6 };
        let s = c.render(&Frame { size: (6, 6), uploads: vec![part], ..Default::default() }).unwrap();
        assert!(s.incomplete);
        assert_eq!(s.created, 1);
        assert!(c.backend.log.iter().any(|l| l == "delete 1"));
        assert!(c.has_texture(WINDOW_TEXTURE, (6, 6)));
    }

    #[test]
    fn draws_without_a_texture_are_skipped_and_clips_are_set_once() {
        let mut c = Compositor::new(Fake::default());
        let px = vec![0u32; 4];
        let clip = Some(IRect::new(0, 0, 1, 1));
        let mut a = Draw::opaque_rect(7, IRect::new(0, 0, 2, 2));
        a.clip = clip;
        let mut b = Draw::opaque_rect(WINDOW_TEXTURE, IRect::new(0, 0, 2, 2));
        b.clip = clip;
        let mut d = Draw::opaque_rect(WINDOW_TEXTURE, IRect::new(0, 0, 2, 2));
        d.opacity = 0.5;
        let f = Frame { size: (2, 2), uploads: vec![whole(WINDOW_TEXTURE, 2, 2, &px)], draws: vec![a, b, b, d], ..Default::default() };
        let s = c.render(&f).unwrap();
        assert_eq!(s.draws, 3);
        let scissors = c.backend.log.iter().filter(|l| l.starts_with("scissor")).count();
        assert_eq!(scissors, 2, "set for the clipped draws, cleared after them: {:?}", c.backend.log);
    }

    #[test]
    fn retain_deletes_what_the_caller_no_longer_wants() {
        let mut c = Compositor::new(Fake::default());
        let px = vec![0u32; 4];
        c.render(&Frame { size: (2, 2), uploads: vec![whole(1, 2, 2, &px), whole(2, 2, 2, &px), whole(3, 2, 2, &px)], ..Default::default() }).unwrap();
        c.retain(|k| k == 2);
        assert_eq!(c.texture_count(), 1);
        assert!(c.has_texture(2, (2, 2)));
    }

    #[test]
    fn a_texture_that_cannot_be_created_fails_the_frame() {
        let mut c = Compositor::new(Fake { fail_create: true, ..Default::default() });
        let px = vec![0u32; 4];
        assert!(c.render(&Frame { size: (2, 2), uploads: vec![whole(1, 2, 2, &px)], ..Default::default() }).is_err());
    }
}
