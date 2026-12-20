//! Items a tile cannot paint from its own pixels alone, and how far they
//! reach: a `backdrop-filter` filters what is under its whole box (a blur
//! mirrors that box at its edges), a 3D group is one texture over its whole
//! projected extent. A tile that meets such an item is painted as a larger
//! window that holds the item entirely and cropped, so every pixel comes
//! out as in a paint of the whole surface.

use crate::display_list::DisplayItem;
use rabbithole_gfx::{Matrix, Rect};

/// Margin around a box, in device px: pixel snapping and antialiasing.
const MARGIN: f32 = 2.0;

/// Largest item (CSS px area) a tile window is grown to hold. Bigger ones
/// would be rastered again by every tile they touch: they are painted whole.
pub const MAX_REACH_AREA: f32 = 360_000.0;

/// What an item that reads beyond a tile is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReachKind {
    Backdrop,
    Group3d,
}

/// One such item.
#[derive(Debug, Clone)]
pub struct Reach {
    pub kind: ReachKind,
    /// Where it can paint or read, on the surface in device px (grown by a
    /// small margin). `None`: unknown or unbounded.
    pub bounds: Option<Rect>,
    /// How many filter, blend, isolation or mask groups it sits in.
    pub depth: usize,
}

struct Walk {
    out: Vec<Reach>,
    fixed_origin: (f32, f32),
}

impl Walk {
    fn run(&mut self, items: &[DisplayItem], m0: Matrix, d0: (f32, f32), depth: usize) {
        use DisplayItem as D;
        let (mut m, mut dx, mut dy) = (m0, d0.0, d0.1);
        let mut transforms: Vec<(Matrix, f32, f32)> = Vec::new();
        let mut fixed: Option<(Matrix, f32, f32)> = None;
        for it in items {
            match it {
                D::PushTransform(t) => {
                    transforms.push((m, dx, dy));
                    if (t[0] - 1.0).abs() < 1e-6 && t[1].abs() < 1e-6 && t[2].abs() < 1e-6 && (t[3] - 1.0).abs() < 1e-6 {
                        dx += t[4];
                        dy += t[5];
                    } else {
                        let tr = [1.0, 0.0, 0.0, 1.0, dx, dy];
                        let ti = [1.0, 0.0, 0.0, 1.0, -dx, -dy];
                        let mm = rabbithole_style::multiply_matrix(rabbithole_style::multiply_matrix(tr, *t), ti);
                        m = rabbithole_style::multiply_matrix(m, mm);
                    }
                }
                D::PopTransform => {
                    if let Some((pm, px, py)) = transforms.pop() {
                        (m, dx, dy) = (pm, px, py);
                    }
                }
                D::PushFixed => {
                    fixed = Some((m, dx, dy));
                    (dx, dy) = self.fixed_origin;
                }
                D::PopFixed => {
                    if let Some((pm, px, py)) = fixed.take() {
                        (m, dx, dy) = (pm, px, py);
                    }
                }
                D::BackdropFilter { rect, .. } => {
                    let r = rabbithole_gfx::path::transform_rect_bounds(&m, rect.translate(dx, dy));
                    self.out.push(Reach { kind: ReachKind::Backdrop, bounds: finite(grow(r, MARGIN)), depth });
                }
                D::Transform3d(g) => {
                    let b = crate::paint3d::group_bounds(g, &m, dx, dy);
                    self.out.push(Reach { kind: ReachKind::Group3d, bounds: b.and_then(|b| finite(grow(b, MARGIN + 1.0))), depth });
                }
                D::Filtered { items, .. } | D::Isolated { items, .. } | D::Blended { items, .. } | D::LayerMask(items) => self.run(items, m, (dx, dy), depth + 1),
                D::MaskComposite(parts) => {
                    for (items, ..) in parts {
                        self.run(items, m, (dx, dy), depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

fn grow(r: Rect, e: f32) -> Rect {
    Rect::new(r.x - e, r.y - e, r.w + 2.0 * e, r.h + 2.0 * e)
}

fn finite(r: Rect) -> Option<Rect> {
    (r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()).then_some(r)
}

/// Every backdrop filter and 3D group in `items` (in nested groups too),
/// with its place on the surface of a view at `scale` scrolled by `scroll`
/// (document CSS px), `fixed_origin` the offset of fixed content.
pub fn reaches(items: &[DisplayItem], scale: f32, scroll: (f32, f32), fixed_origin: (f32, f32)) -> Vec<Reach> {
    let mut w = Walk { out: Vec::new(), fixed_origin };
    w.run(items, [scale, 0.0, 0.0, scale, 0.0, 0.0], (-scroll.0, -scroll.1), 0);
    w.out
}

/// Are there any (a quick scan, no geometry)?
pub fn has_reach(items: &[DisplayItem]) -> bool {
    use DisplayItem as D;
    items.iter().any(|it| match it {
        D::BackdropFilter { .. } | D::Transform3d(_) => true,
        D::Filtered { items, .. } | D::Isolated { items, .. } | D::Blended { items, .. } | D::LayerMask(items) => has_reach(items),
        D::MaskComposite(parts) => parts.iter().any(|(items, ..)| has_reach(items)),
        _ => false,
    })
}

/// A tile window (device px) grown until it holds every item it meets
/// entirely, cut at the surface's top and left edges (the paint of the
/// surface is cut there too). `None`: the window is the tile.
pub fn grown_window(tile: (i32, i32, u32, u32), reaches: &[Reach]) -> Option<(i32, i32, u32, u32)> {
    let (mut x0, mut y0, mut x1, mut y1) = (tile.0, tile.1, tile.0 + tile.2 as i32, tile.1 + tile.3 as i32);
    let (t0, t1, t2, t3) = (x0, y0, x1, y1);
    loop {
        let mut changed = false;
        for r in reaches {
            let Some(b) = r.bounds else { continue };
            let (bx0, by0) = ((b.x.floor() as i32).max(0), (b.y.floor() as i32).max(0));
            let (bx1, by1) = (b.right().ceil() as i32, b.bottom().ceil() as i32);
            if bx1 <= x0 || bx0 >= x1 || by1 <= y0 || by0 >= y1 || bx1 <= bx0 || by1 <= by0 {
                continue;
            }
            if bx0 < x0 || by0 < y0 || bx1 > x1 || by1 > y1 {
                x0 = x0.min(bx0);
                y0 = y0.min(by0);
                x1 = x1.max(bx1);
                y1 = y1.max(by1);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    ((x0, y0, x1, y1) != (t0, t1, t2, t3)).then(|| (x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
}

/// Do the items need the whole surface painted at once: a reach that is
/// unbounded or too big for tiles to repeat (see [`MAX_REACH_AREA`])?
pub fn needs_whole_paint_base(items: &[DisplayItem]) -> bool {
    if !has_reach(items) {
        return false;
    }
    reaches(items, 1.0, (0.0, 0.0), (0.0, 0.0)).iter().any(|r| match r.bounds {
        None => true,
        Some(b) => b.w * b.h > MAX_REACH_AREA,
    })
}


/// One line per item that makes `needs_whole_paint` true (kind, bounds in
/// document CSS px, nesting depth) and whether tiles now take it, for
/// diagnostics (`RH_TILE_CENSUS`).
pub fn census(items: &[DisplayItem]) -> String {
    let list = reaches(items, 1.0, (0.0, 0.0), (0.0, 0.0));
    let mut out = format!("{} items, whole_base_now={}", list.len(), needs_whole_paint_base(items));
    for r in list.iter().take(12) {
        let kind = match r.kind {
            ReachKind::Backdrop => "backdrop",
            ReachKind::Group3d => "3d",
        };
        match r.bounds {
            Some(b) => out += &format!("; {kind} {:.0}x{:.0}@{:.0},{:.0} depth {} {}", b.w, b.h, b.x, b.y, r.depth, if b.w * b.h > MAX_REACH_AREA { "too-big" } else { "ok" }),
            None => out += &format!("; {kind} unbounded depth {}", r.depth),
        }
    }
    out
}
