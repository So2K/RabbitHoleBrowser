//! The window canvas as a frame: one texture of the canvas, one opaque quad
//! at the content origin, the background colour around it.

use super::backend::IRect;
use super::compositor::{Draw, Frame, Upload, WINDOW_TEXTURE};
use super::plan::{background, UploadPlan};

/// The painted window canvas.
pub struct WindowCanvas<'a> {
    /// `size.0 * size.1` pixels, `0x00RRGGBB`.
    pub pixels: &'a [u32],
    /// Canvas size.
    pub size: (usize, usize),
    /// Window surface size.
    pub full: (usize, usize),
    /// Where the canvas sits in the window (below the status bar).
    pub origin: (usize, usize),
    /// Colour of the window around the canvas.
    pub bg: u32,
}

/// The frame that shows `canvas`, uploading what `plan` says.
pub fn window_frame<'a>(canvas: &WindowCanvas<'a>, plan: UploadPlan) -> Frame<'a> {
    let (cw, ch) = canvas.size;
    let size = (cw as u32, ch as u32);
    let mut uploads = Vec::new();
    match plan {
        UploadPlan::Skip => {}
        UploadPlan::Full => uploads.push(Upload { key: WINDOW_TEXTURE, size, rect: IRect::new(0, 0, cw as i32, ch as i32), pixels: canvas.pixels, stride: cw }),
        UploadPlan::Rect(d) => uploads.push(Upload {
            key: WINDOW_TEXTURE,
            size,
            rect: IRect::new(d.x as i32, d.y as i32, d.w as i32, d.h as i32),
            pixels: &canvas.pixels[d.y * cw + d.x..],
            stride: cw,
        }),
    }
    let dst = IRect::new(canvas.origin.0 as i32, canvas.origin.1 as i32, cw as i32, ch as i32);
    Frame {
        size: (canvas.full.0 as u32, canvas.full.1 as u32),
        clear: background(canvas.bg),
        uploads,
        draws: vec![Draw::opaque_rect(WINDOW_TEXTURE, dst)],
    }
}

#[cfg(test)]
mod tests {
    use super::super::compositor::fake::Fake;
    use super::super::compositor::Compositor;
    use super::*;
    use crate::gui::present_damage::DRect;

    #[test]
    fn the_canvas_is_drawn_at_its_origin_over_the_background() {
        let px = vec![0x0012_3456u32; 4 * 2];
        let c = WindowCanvas { pixels: &px, size: (4, 2), full: (6, 5), origin: (1, 2), bg: 0x00ff_ffff };
        let f = window_frame(&c, UploadPlan::Full);
        assert_eq!(f.size, (6, 5));
        assert_eq!(f.clear, [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(f.uploads.len(), 1);
        assert!(f.uploads[0].whole());
        assert_eq!(f.draws[0].corners, IRect::new(1, 2, 4, 2).corners());
        assert!(f.draws[0].opaque);
    }

    #[test]
    fn a_rect_upload_points_at_its_first_pixel() {
        let px: Vec<u32> = (0..10 * 10).collect();
        let c = WindowCanvas { pixels: &px, size: (10, 10), full: (10, 10), origin: (0, 0), bg: 0 };
        let f = window_frame(&c, UploadPlan::Rect(DRect { x: 3, y: 4, w: 2, h: 5 }));
        let u = f.uploads[0];
        assert_eq!(u.rect, IRect::new(3, 4, 2, 5));
        assert_eq!(u.pixels[0], 43);
        assert_eq!(u.stride, 10);
        // The last row of the rectangle is inside the slice.
        assert!(u.pixels.len() >= 4 * u.stride + 2);
        assert!(window_frame(&c, UploadPlan::Skip).uploads.is_empty());
    }

    #[test]
    fn damage_frames_keep_the_texture_and_upload_less() {
        let px = vec![0u32; 100 * 100];
        let c = WindowCanvas { pixels: &px, size: (100, 100), full: (100, 100), origin: (0, 0), bg: 0 };
        let mut comp = Compositor::new(Fake::default());
        let full = comp.render(&window_frame(&c, UploadPlan::Full)).unwrap();
        assert_eq!(full.uploaded_bytes, 100 * 100 * 4);
        let part = comp.render(&window_frame(&c, UploadPlan::Rect(DRect { x: 0, y: 10, w: 100, h: 5 }))).unwrap();
        assert_eq!((part.created, part.uploaded_bytes, part.draws), (0, 100 * 5 * 4, 1));
        let skip = comp.render(&window_frame(&c, UploadPlan::Skip)).unwrap();
        assert_eq!((skip.uploads, skip.draws), (0, 1), "an unchanged canvas is still drawn");
    }
}
