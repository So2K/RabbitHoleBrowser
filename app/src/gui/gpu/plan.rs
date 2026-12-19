//! What a window frame uploads: the dirty rectangle of the canvas, or all of
//! it. Pure logic.

use super::super::present_damage::{DRect, Damage};

/// What to write into the window texture before drawing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadPlan {
    /// Nothing changed: draw the texture as it is.
    Skip,
    /// The whole canvas.
    Full,
    /// Only this rectangle (canvas px).
    Rect(DRect),
}

/// A rectangle covering at least this share (percent) of the canvas is
/// uploaded as the whole canvas: one call that writes contiguous memory
/// is cheaper than a nearly as large one with a row stride.
pub const FULL_SHARE_PERCENT: usize = 60;

/// Plan the upload of a `cw` x `ch` canvas. `have_texture`: the window
/// texture exists with this size and holds the previous canvas. `damage` is
/// what differs from that canvas (`None`: everything).
pub fn window_upload(damage: Damage, canvas: (usize, usize), have_texture: bool) -> UploadPlan {
    let (cw, ch) = canvas;
    if !have_texture || cw == 0 || ch == 0 {
        return UploadPlan::Full;
    }
    let Some(d) = damage else { return UploadPlan::Full };
    if d.is_empty() {
        return UploadPlan::Skip;
    }
    // Clamp to the canvas (the tracker never gives more, but a stale
    // rectangle after a resize must not read outside the pixels).
    let (x, y) = (d.x.min(cw), d.y.min(ch));
    let (r, b) = (d.right().min(cw), d.bottom().min(ch));
    if r <= x || b <= y {
        return UploadPlan::Skip;
    }
    let area = (r - x) * (b - y);
    if area * 100 >= cw * ch * FULL_SHARE_PERCENT {
        return UploadPlan::Full;
    }
    UploadPlan::Rect(DRect { x, y, w: r - x, h: b - y })
}

/// Bytes the plan writes.
pub fn plan_bytes(plan: UploadPlan, canvas: (usize, usize)) -> usize {
    match plan {
        UploadPlan::Skip => 0,
        UploadPlan::Full => canvas.0 * canvas.1 * 4,
        UploadPlan::Rect(d) => d.w * d.h * 4,
    }
}

/// The colour a window margin shows: the canvas pixel `bg` (`0x00RRGGBB`)
/// as opaque premultiplied RGBA.
pub fn background(bg: u32) -> [f32; 4] {
    let c = |shift: u32| ((bg >> shift) & 0xff) as f32 / 255.0;
    [c(16), c(8), c(0), 1.0]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: usize, y: usize, w: usize, h: usize) -> DRect {
        DRect { x, y, w, h }
    }

    #[test]
    fn no_texture_or_unknown_damage_uploads_everything() {
        let c = (100, 200);
        assert_eq!(window_upload(Some(r(0, 0, 1, 1)), c, false), UploadPlan::Full);
        assert_eq!(window_upload(None, c, true), UploadPlan::Full);
        assert_eq!(window_upload(None, c, false), UploadPlan::Full);
    }

    #[test]
    fn an_unchanged_canvas_uploads_nothing() {
        assert_eq!(window_upload(Some(r(0, 0, 0, 0)), (100, 200), true), UploadPlan::Skip);
        assert_eq!(plan_bytes(UploadPlan::Skip, (100, 200)), 0);
    }

    #[test]
    fn a_small_rectangle_is_uploaded_alone() {
        let d = r(10, 20, 30, 40);
        let p = window_upload(Some(d), (100, 200), true);
        assert_eq!(p, UploadPlan::Rect(d));
        assert_eq!(plan_bytes(p, (100, 200)), 30 * 40 * 4);
    }

    #[test]
    fn a_large_rectangle_becomes_a_full_upload() {
        // 60% of the area and above.
        assert_eq!(window_upload(Some(r(0, 0, 100, 120)), (100, 200), true), UploadPlan::Full);
        assert_eq!(window_upload(Some(r(0, 0, 100, 119)), (100, 200), true), UploadPlan::Rect(r(0, 0, 100, 119)));
        assert_eq!(plan_bytes(UploadPlan::Full, (100, 200)), 100 * 200 * 4);
    }

    #[test]
    fn a_rectangle_outside_the_canvas_is_clamped() {
        assert_eq!(window_upload(Some(r(90, 190, 50, 50)), (100, 200), true), UploadPlan::Rect(r(90, 190, 10, 10)));
        assert_eq!(window_upload(Some(r(150, 10, 5, 5)), (100, 200), true), UploadPlan::Skip);
    }

    #[test]
    fn the_background_is_the_canvas_pixel() {
        assert_eq!(background(0x00ff_0000), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(background(0x0000_00ff), [0.0, 0.0, 1.0, 1.0]);
        assert_eq!(background(0xffff_ffff), [1.0, 1.0, 1.0, 1.0]);
    }
}
