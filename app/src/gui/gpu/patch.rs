//! Rectangles of the page area the CPU composes while the GPU draws the rest
//! from tiles: where a cross-site child frame replaces its marker pixels,
//! and where a video picture is composited. The CPU runs the same code as
//! for a whole page (`Frame::present_patches`, `Tree::present`) inside the
//! rectangles, uploads them with the window canvas, and the plan draws them
//! over the page as window quads. Pure logic.

use super::scene::IRect;
use rabbithole_engine::gfx::Rect;

/// Most rectangles a frame may patch (more go to the CPU).
pub const MAX_PATCHES: usize = 8;

/// A patch set covering at least this share (percent) of the page area is
/// not worth it: the CPU composes the whole area instead.
pub const MAX_SHARE_PERCENT: i64 = 60;

/// `r` widened to whole device px and cut to `area`.
pub fn pixels_of(r: Rect, area: IRect) -> IRect {
    if !(r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()) {
        return IRect::new(0, 0, 0, 0);
    }
    let (x0, y0) = (r.x.floor() as i64, r.y.floor() as i64);
    let (x1, y1) = (r.right().ceil() as i64, r.bottom().ceil() as i64);
    let c = |v: i64| v.clamp(i32::MIN as i64 / 2, i32::MAX as i64 / 2) as i32;
    IRect::new(c(x0), c(y0), c(x1 - x0), c(y1 - y0)).intersect(&area)
}

/// The union of rectangles that overlap or touch, until none do (a patch
/// is composed once however many children share its pixels).
pub fn merge(mut rects: Vec<IRect>) -> Vec<IRect> {
    rects.retain(|r| !r.is_empty());
    loop {
        let mut merged = false;
        'scan: for i in 0..rects.len() {
            for j in i + 1..rects.len() {
                let (a, b) = (rects[i], rects[j]);
                if a.grow(1).intersects(&b) {
                    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
                    rects[i] = IRect::new(x0, y0, a.right().max(b.right()) - x0, a.bottom().max(b.bottom()) - y0);
                    rects.swap_remove(j);
                    merged = true;
                    break 'scan;
                }
            }
        }
        if !merged {
            break;
        }
    }
    rects.sort_by_key(|r| (r.y, r.x));
    rects
}

/// Is composing `rects` on the CPU cheaper than composing the area?
pub fn within_budget(rects: &[IRect], area: IRect) -> bool {
    let sum: i64 = rects.iter().map(|r| r.w as i64 * r.h as i64).sum();
    rects.len() <= MAX_PATCHES && sum * 100 < area.w as i64 * area.h as i64 * MAX_SHARE_PERCENT
}

/// The smallest rectangle holding all of `rects` (device px, non-negative).
pub fn bounds(rects: &[IRect]) -> Option<IRect> {
    let first = *rects.first()?;
    Some(rects[1..].iter().fold(first, |a, b| {
        let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
        IRect::new(x0, y0, a.right().max(b.right()) - x0, a.bottom().max(b.bottom()) - y0)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: IRect = IRect::new(0, 40, 700, 800);

    #[test]
    fn fractional_rectangles_widen_to_whole_pixels_inside_the_area() {
        assert_eq!(pixels_of(Rect::new(10.4, 50.6, 20.0, 30.0), AREA), IRect::new(10, 50, 21, 31));
        assert_eq!(pixels_of(Rect::new(-5.0, 30.0, 100.0, 50.0), AREA), IRect::new(0, 40, 95, 40));
        assert!(pixels_of(Rect::new(0.0, 900.0, 10.0, 10.0), AREA).is_empty());
        assert!(pixels_of(Rect::new(f32::NAN, 0.0, 10.0, 10.0), AREA).is_empty());
    }

    #[test]
    fn overlapping_and_touching_rectangles_merge() {
        let m = merge(vec![IRect::new(0, 0, 10, 10), IRect::new(10, 0, 10, 10), IRect::new(100, 100, 5, 5), IRect::new(5, 5, 10, 10)]);
        assert_eq!(m, vec![IRect::new(0, 0, 20, 15), IRect::new(100, 100, 5, 5)]);
        assert!(merge(vec![IRect::new(0, 0, 0, 5)]).is_empty());
    }

    #[test]
    fn the_budget_counts_pixels_and_rectangles() {
        assert!(within_budget(&[IRect::new(0, 100, 300, 250)], AREA));
        assert!(!within_budget(&[IRect::new(0, 40, 700, 800)], AREA));
        assert!(!within_budget(&[IRect::new(0, 40, 700, 500)], AREA), "62% of the area");
        assert!(within_budget(&[IRect::new(0, 40, 700, 470)], AREA), "58%");
        let many: Vec<IRect> = (0..9).map(|i| IRect::new(i * 20, 100, 10, 10)).collect();
        assert!(!within_budget(&many, AREA));
    }

    #[test]
    fn bounds_of_a_set() {
        assert_eq!(bounds(&[]), None);
        assert_eq!(bounds(&[IRect::new(5, 6, 10, 10), IRect::new(50, 2, 5, 5)]), Some(IRect::new(5, 2, 50, 14)));
    }
}
