//! The play button drawn on a video that waits for a tap (see
//! `paint_blocked_play`): where it is and whether the user can see it at a
//! point. A tap on the visible button belongs to the button, whatever element
//! the page put over the video (many pages make the video click-through or lay
//! a transparent link over it); a tap where something else paints belongs to
//! the page.

use crate::display_list::DisplayItem as D;
use rabbithole_gfx::path::{invert, multiply, transform_point};
use rabbithole_gfx::{Matrix, Point, Rect, IDENTITY};

/// Smallest touch target of the button, in CSS px (kept inside the video).
pub const TARGET: f32 = 48.0;
/// What is painted over the button hides it when it covers more than this
/// much of it at the tapped point (a dark gradient over the video that is
/// transparent where our button sits does not; text and opaque boxes do).
pub const COVER_LIMIT: f32 = 0.5;

/// The round button and its touch target for a video with content box
/// `content`; `None` when the box is too small to draw a button.
pub fn blocked_play_button(content: Rect) -> Option<(Rect, Rect)> {
    let side = content.w.min(content.h);
    if side < 16.0 {
        return None;
    }
    let d = (side * 0.3).clamp(32.0, 72.0).min(side);
    let t = d.max(TARGET).min(side);
    let (cx, cy) = (content.x + content.w / 2.0, content.y + content.h / 2.0);
    Some((Rect::new(cx - d / 2.0, cy - d / 2.0, d, d), Rect::new(cx - t / 2.0, cy - t / 2.0, t, t)))
}

/// Size of the play triangle drawn on the circle (see `paint_blocked_play`).
pub fn circle_triangle_size(circle: &Rect) -> f32 {
    circle.w * 0.4
}

fn contains(r: &Rect, p: Point) -> bool {
    p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h
}

struct Walk {
    /// Cumulative transform (items' space to document space).
    cum: Vec<Matrix>,
    /// Active clips with the inverse of the cumulative transform at their push.
    clips: Vec<(Rect, Matrix)>,
    /// Depth of `PushFixed` (items in viewport coordinates).
    fixed: u32,
    /// Offscreen layers: what is left of the button's visibility inside.
    layers: Vec<f32>,
    /// What is left of the button's visibility after what is painted over it
    /// (1: nothing; 0: fully hidden).
    trans: f32,
    doc_pt: Point,
    view_pt: Point,
    circle: Rect,
    target: Rect,
    /// The button was reached; `visible` says whether the point is on it.
    found: bool,
    /// Items of the button's own play triangle still to skip (drawn right
    /// after the circle).
    skip: usize,
    visible: bool,
    /// The button is somewhere this walk cannot follow it (filters, 3D).
    unsure: bool,
}

impl Walk {
    fn point(&self) -> Point {
        if self.fixed > 0 { self.view_pt } else { self.doc_pt }
    }

    /// The point in the current item space.
    fn local(&self) -> Point {
        let m = self.cum.last().copied().unwrap_or(IDENTITY);
        transform_point(&invert(&m), self.point())
    }

    fn clipped_out(&self) -> bool {
        let p = self.point();
        self.clips.iter().any(|(r, inv)| !contains(r, transform_point(inv, p)))
    }

    /// Something painting with opacity `a` (0..=1) at the point lies over the button.
    fn cover(&mut self, a: f32) {
        let a = a.clamp(0.0, 1.0);
        if let Some(top) = self.layers.last_mut() {
            *top *= 1.0 - a;
        } else {
            self.trans *= 1.0 - a;
        }
    }

    fn items(&mut self, items: &[D]) {
        for item in items {
            self.item(item);
        }
    }

    fn item(&mut self, item: &D) {
        match item {
            D::PushTransform(m) => {
                let top = self.cum.last().copied().unwrap_or(IDENTITY);
                self.cum.push(multiply(&top, m));
            }
            D::PopTransform => {
                if self.cum.len() > 1 {
                    self.cum.pop();
                }
            }
            D::PushClip(r) | D::PushClipRounded(r, _) | D::PushClipPath { bounds: r, .. } => {
                // (A rounded or path clip is taken as its bounds.)
                let top = self.cum.last().copied().unwrap_or(IDENTITY);
                self.clips.push((*r, invert(&top)));
            }
            D::PopClip => {
                self.clips.pop();
            }
            D::PushFixed => self.fixed += 1,
            D::PopFixed => self.fixed = self.fixed.saturating_sub(1),
            D::PushLayer(_) => self.layers.push(1.0),
            D::PopLayer(alpha) => {
                if let Some(left) = self.layers.pop() {
                    // The layer covers what its items cover, as much as its opacity.
                    self.cover((1.0 - left) * alpha.clamp(0.0, 1.0));
                }
            }
            D::Isolated { items, .. } => self.items(items),
            D::Rect { rect, color, radius } if !self.found => {
                if *rect == self.circle && *radius > 0.0 && color.a == 160 {
                    self.found = true;
                    self.skip = (circle_triangle_size(&self.circle)).ceil().max(2.0) as usize;
                    // The button is on the point when the point is in its
                    // touch target and in every clip around it.
                    let p = self.local();
                    self.visible = contains(&self.target, p) && !self.clipped_out();
                }
            }
            _ if !self.found => {
                // Before the button: only a group holding it matters, and the
                // walk cannot follow it through an effect.
                if let D::Filtered { items, .. } | D::Blended { items, .. } = item {
                    if holds_button(items, &self.circle) {
                        self.unsure = true;
                    }
                }
                if let D::Transform3d(g) = item {
                    if holds_button(&g.items, &self.circle) {
                        self.unsure = true;
                    }
                }
            }
            _ if self.skip > 0 => self.skip -= 1,
            _ if !self.visible => {}
            _ => {
                let a = self.opacity_here(item);
                if a > 0.0 {
                    self.cover(a);
                }
            }
        }
    }

    /// How opaque `item` (after the button in paint order) is at the point:
    /// 0 where it paints nothing there. Gradients are evaluated at the point;
    /// images, text, borders and effects count as opaque where their bounds
    /// hold the point (what they draw there is not known), so unsure cases give
    /// the tap to the page.
    fn opacity_here(&self, item: &D) -> f32 {
        if self.clipped_out() {
            return 0.0;
        }
        let p = self.local();
        let alpha = |c: u8| c as f32 / 255.0;
        match item {
            D::Rect { rect, color, .. } => if contains(rect, p) { alpha(color.a) } else { 0.0 },
            D::RectRadii { rect, paint, .. } => if contains(rect, p) { paint_alpha(paint, p) } else { 0.0 },
            D::Image { rect, opacity, .. } => if contains(rect, p) { *opacity } else { 0.0 },
            D::ImageTiled { area, opacity, .. } => if contains(area, p) { *opacity } else { 0.0 },
            D::Border { rect, widths, .. } => {
                let inner = Rect::new(rect.x + widths[3], rect.y + widths[0], (rect.w - widths[1] - widths[3]).max(0.0), (rect.h - widths[0] - widths[2]).max(0.0));
                if contains(rect, p) && !contains(&inner, p) { 1.0 } else { 0.0 }
            }
            D::Text { x, y, size, text, letter_spacing, .. } => {
                let w = text.chars().count() as f32 * (size * 0.62 + letter_spacing.abs());
                if contains(&Rect::new(*x, *y - size, w, size * 1.3), p) { 1.0 } else { 0.0 }
            }
            D::Line { x0, y0, x1, y1, width, .. } => {
                let r = Rect::new(x0.min(*x1) - width, y0.min(*y1) - width, (x0 - x1).abs() + 2.0 * width, (y0 - y1).abs() + 2.0 * width);
                if contains(&r, p) { 1.0 } else { 0.0 }
            }
            // Effects over the button (a filter, a blend, a backdrop blur)
            // alter what is shown there: count them as painting.
            D::Filtered { bounds, .. } | D::Blended { bounds, .. } => if contains(bounds, p) { 1.0 } else { 0.0 },
            D::BackdropFilter { rect, .. } => if contains(rect, p) { 1.0 } else { 0.0 },
            // Shadows are soft and mostly beside their box, and a 3D group
            // later in paint order is not projected here: neither is counted.
            _ => 0.0,
        }
    }
}

/// How opaque `paint` is at `p` (the space the item was painted in).
fn paint_alpha(paint: &rabbithole_gfx::Paint, p: Point) -> f32 {
    match paint {
        rabbithole_gfx::Paint::Solid(c) => c.a as f32 / 255.0,
        other => rabbithole_gfx::paint::Shader::new(other, &IDENTITY).color_at_point(p).a as f32 / 255.0,
    }
}

fn holds_button(items: &[D], circle: &Rect) -> bool {
    items.iter().any(|i| match i {
        D::Rect { rect, radius, color, .. } => rect == circle && *radius > 0.0 && color.a == 160,
        D::Isolated { items, .. } | D::Filtered { items, .. } | D::Blended { items, .. } => holds_button(items, circle),
        D::Transform3d(g) => holds_button(&g.items, circle),
        _ => false,
    })
}

/// Where the touch target of the play button of the blocked video with
/// content box `content` really is in document coordinates: the display list
/// is followed through translations and scales (a transformed ancestor, the
/// scrolled content of a scroll container), so a button in a carousel or under
/// `transform: translateZ(0)` is found where it is painted. `None` when the
/// button is fixed to the viewport, rotated or skewed, inside an effect this
/// cannot follow, or not painted.
pub fn blocked_button_target(items: &[D], content: Rect) -> Option<Rect> {
    let (circle, target) = blocked_play_button(content)?;
    fn find(items: &[D], circle: &Rect, cum: &mut Vec<Matrix>, fixed: &mut u32) -> Option<Option<Matrix>> {
        for item in items {
            match item {
                D::PushTransform(m) => {
                    let top = cum.last().copied().unwrap_or(IDENTITY);
                    cum.push(multiply(&top, m));
                }
                D::PopTransform => {
                    if cum.len() > 1 {
                        cum.pop();
                    }
                }
                D::PushFixed => *fixed += 1,
                D::PopFixed => *fixed = fixed.saturating_sub(1),
                D::Rect { rect, color, radius } if rect == circle && *radius > 0.0 && color.a == 160 => {
                    return Some(if *fixed == 0 { cum.last().copied() } else { None });
                }
                D::Isolated { items, .. } => {
                    if let Some(found) = find(items, circle, cum, fixed) {
                        return Some(found);
                    }
                }
                D::Filtered { items, .. } | D::Blended { items, .. } if holds_button(items, circle) => return Some(None),
                D::Transform3d(g) if holds_button(&g.items, circle) => return Some(None),
                _ => {}
            }
        }
        None
    }
    let m = find(items, &circle, &mut vec![IDENTITY], &mut 0)??;
    if m[1].abs() > 1e-4 || m[2].abs() > 1e-4 || m[0] <= 0.0 || m[3] <= 0.0 {
        return None;
    }
    let a = transform_point(&m, Point::new(target.x, target.y));
    let b = transform_point(&m, Point::new(target.x + target.w, target.y + target.h));
    let r = Rect::new(a.x, a.y, b.x - a.x, b.y - a.y);
    (r.x.is_finite() && r.y.is_finite() && r.w.is_finite() && r.h.is_finite()).then_some(r)
}

/// Whether the play button of the blocked video with content box `content` is
/// visible at the point (`doc_pt` in document coordinates, `view_pt` in
/// viewport coordinates, for items fixed to the viewport) and inside its touch
/// target. Plain translations, scales, rotations and clips are followed;
/// when the button sits inside a filter, a blend or a 3D group, this says no
/// and the tap goes to the page.
pub fn blocked_button_visible(items: &[D], content: Rect, doc_pt: (f32, f32), view_pt: (f32, f32)) -> bool {
    let Some((circle, target)) = blocked_play_button(content) else { return false };
    let mut w = Walk {
        cum: vec![IDENTITY],
        clips: Vec::new(),
        fixed: 0,
        layers: Vec::new(),
        doc_pt: Point::new(doc_pt.0, doc_pt.1),
        view_pt: Point::new(view_pt.0, view_pt.1),
        circle,
        target,
        found: false,
        skip: 0,
        visible: true,
        trans: 1.0,
        unsure: false,
    };
    w.items(items);
    w.found && w.visible && !w.unsure && w.trans >= 1.0 - COVER_LIMIT
}

#[cfg(test)]
mod tests {
    use super::*;
    use rabbithole_gfx::Color;

    fn button(content: Rect) -> Vec<D> {
        let (circle, _) = blocked_play_button(content).unwrap();
        let mut items = vec![D::Rect { rect: content, color: Color::rgb(24, 24, 24), radius: 0.0 }, D::Rect { rect: circle, color: Color::rgba(0, 0, 0, 160), radius: circle.w / 2.0 }];
        // The play triangle: slices of the same circle, drawn right after it.
        for _ in 0..circle_triangle_size(&circle).ceil().max(2.0) as usize {
            items.push(D::Rect { rect: Rect::new(circle.x + 10.0, circle.y + 10.0, 1.0, 10.0), color: Color::rgb(255, 255, 255), radius: 0.0 });
        }
        items
    }

    #[test]
    fn the_target_is_48px_inside_the_box() {
        let (c, t) = blocked_play_button(Rect::new(0.0, 0.0, 100.0, 100.0)).unwrap();
        assert_eq!((c.w, t.w), (32.0, 48.0));
        let (c, t) = blocked_play_button(Rect::new(0.0, 0.0, 30.0, 30.0)).unwrap();
        assert_eq!((c.w, t.w), (30.0, 30.0));
        assert!(blocked_play_button(Rect::new(0.0, 0.0, 12.0, 12.0)).is_none());
    }

    #[test]
    fn the_target_is_found_where_the_display_list_paints_it() {
        let content = Rect::new(10.0, 10.0, 200.0, 100.0);
        let items = button(content);
        let (_, t) = blocked_play_button(content).unwrap();
        assert_eq!(blocked_button_target(&items, content), Some(t));
        let moved = [vec![D::PushTransform([1.0, 0.0, 0.0, 1.0, 100.0, -30.0])], items.clone(), vec![D::PopTransform]].concat();
        assert_eq!(blocked_button_target(&moved, content), Some(Rect::new(t.x + 100.0, t.y - 30.0, t.w, t.h)));
        let scaled = [vec![D::PushTransform([2.0, 0.0, 0.0, 2.0, 0.0, 0.0])], items.clone(), vec![D::PopTransform]].concat();
        assert_eq!(blocked_button_target(&scaled, content), Some(Rect::new(t.x * 2.0, t.y * 2.0, t.w * 2.0, t.h * 2.0)));
        // A transform that was popped does not move what follows.
        let after = [vec![D::PushTransform([1.0, 0.0, 0.0, 1.0, 5.0, 5.0]), D::PopTransform], items.clone()].concat();
        assert_eq!(blocked_button_target(&after, content), Some(t));
        let rotated = [vec![D::PushTransform([0.0, 1.0, -1.0, 0.0, 0.0, 0.0])], items.clone(), vec![D::PopTransform]].concat();
        assert_eq!(blocked_button_target(&rotated, content), None);
        let fixed = [vec![D::PushFixed], items.clone(), vec![D::PopFixed]].concat();
        assert_eq!(blocked_button_target(&fixed, content), None);
        assert_eq!(blocked_button_target(&[], content), None, "not painted");
    }

    #[test]
    fn covered_clipped_and_transformed_buttons() {
        let content = Rect::new(10.0, 10.0, 200.0, 100.0);
        let mut items = button(content);
        let centre = (110.0, 60.0);
        assert!(blocked_button_visible(&items, content, centre, centre));
        // Outside the touch target.
        assert!(!blocked_button_visible(&items, content, (20.0, 20.0), (20.0, 20.0)));
        // An opaque box over it covers it; a transparent one does not.
        let mut over = items.clone();
        over.push(D::Rect { rect: Rect::new(0.0, 0.0, 300.0, 300.0), color: Color::rgba(0, 0, 0, 0), radius: 0.0 });
        assert!(blocked_button_visible(&over, content, centre, centre));
        over.push(D::Rect { rect: Rect::new(0.0, 0.0, 300.0, 300.0), color: Color::rgb(255, 255, 255), radius: 0.0 });
        assert!(!blocked_button_visible(&over, content, centre, centre));
        // Partly covered: the part of the target outside the cover is visible.
        let mut part = items.clone();
        part.push(D::Rect { rect: Rect::new(0.0, 0.0, 110.0, 300.0), color: Color::rgb(255, 0, 0), radius: 0.0 });
        assert!(!blocked_button_visible(&part, content, (100.0, 60.0), (100.0, 60.0)));
        assert!(blocked_button_visible(&part, content, (118.0, 60.0), (118.0, 60.0)));
        // A clip that excludes the point hides the button itself.
        let clipped = [vec![D::PushClip(Rect::new(0.0, 0.0, 50.0, 50.0))], items.clone(), vec![D::PopClip]].concat();
        assert!(!blocked_button_visible(&clipped, content, centre, centre));
        // A translation moves it.
        let moved = [vec![D::PushTransform([1.0, 0.0, 0.0, 1.0, 100.0, 0.0])], items.clone(), vec![D::PopTransform]].concat();
        assert!(!blocked_button_visible(&moved, content, centre, centre));
        assert!(blocked_button_visible(&moved, content, (210.0, 60.0), (210.0, 60.0)));
        // Gradients are read at the point: transparent there, nothing is covered.
        let grad = |a0: u8, a1: u8| {
            let g = rabbithole_gfx::Paint::Linear {
                start: Point::new(0.0, 10.0),
                end: Point::new(0.0, 110.0),
                stops: vec![rabbithole_gfx::ColorStop { offset: 0.0, color: Color::rgba(0, 0, 0, a0) }, rabbithole_gfx::ColorStop { offset: 1.0, color: Color::rgba(0, 0, 0, a1) }],
                repeat: false,
            };
            let mut l = button(content);
            l.push(D::RectRadii { rect: content, radii: [(0.0, 0.0); 4], paint: g });
            l
        };
        // Transparent at the button (alpha 0 up to the middle, dark at the bottom):
        // the centre (y=60, t=0.5) is 0 here.
        let bottom_only = {
            let g = rabbithole_gfx::Paint::Linear {
                start: Point::new(0.0, 10.0),
                end: Point::new(0.0, 110.0),
                stops: vec![
                    rabbithole_gfx::ColorStop { offset: 0.0, color: Color::rgba(0, 0, 0, 0) },
                    rabbithole_gfx::ColorStop { offset: 0.7, color: Color::rgba(0, 0, 0, 0) },
                    rabbithole_gfx::ColorStop { offset: 1.0, color: Color::rgba(0, 0, 0, 220) },
                ],
                repeat: false,
            };
            let mut l = button(content);
            l.push(D::RectRadii { rect: content, radii: [(0.0, 0.0); 4], paint: g });
            l
        };
        assert!(blocked_button_visible(&bottom_only, content, centre, centre), "a gradient that is transparent at the button leaves it visible");
        // 40% black at the button: our button is clearly visible below it.
        assert!(blocked_button_visible(&grad(102, 102), content, centre, centre));
        // 80% black over the whole box hides it.
        assert!(!blocked_button_visible(&grad(204, 204), content, centre, centre));
        // A layer with no opacity covers nothing.
        items.push(D::PushLayer(Rect::new(0.0, 0.0, 300.0, 300.0)));
        items.push(D::Rect { rect: Rect::new(0.0, 0.0, 300.0, 300.0), color: Color::rgb(255, 255, 255), radius: 0.0 });
        items.push(D::PopLayer(0.0));
        assert!(blocked_button_visible(&items, content, centre, centre));
    }
}
