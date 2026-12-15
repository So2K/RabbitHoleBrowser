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
    /// Offscreen layers: whether something painted over the button inside.
    layers: Vec<bool>,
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

    fn cover(&mut self) {
        if let Some(top) = self.layers.last_mut() {
            *top = true;
        } else {
            self.visible = false;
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
            D::PushLayer(_) => self.layers.push(false),
            D::PopLayer(alpha) => {
                if let Some(covered) = self.layers.pop() {
                    // A layer painted with (almost) no opacity covers nothing.
                    if covered && *alpha > 0.02 {
                        self.cover();
                    }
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
                if self.paints_here(item) {
                    self.cover();
                }
            }
        }
    }

    /// Whether `item` (after the button in paint order) paints something at
    /// the point. Unsure cases count as painting, so the page gets the tap.
    fn paints_here(&self, item: &D) -> bool {
        if self.clipped_out() {
            return false;
        }
        let p = self.local();
        match item {
            D::Rect { rect, color, .. } => color.a > 0 && contains(rect, p),
            D::RectRadii { rect, .. } | D::Image { rect, .. } => contains(rect, p),
            D::ImageTiled { area, .. } => contains(area, p),
            D::Border { rect, widths, .. } => {
                contains(rect, p)
                    && !contains(&Rect::new(rect.x + widths[3], rect.y + widths[0], (rect.w - widths[1] - widths[3]).max(0.0), (rect.h - widths[0] - widths[2]).max(0.0)), p)
            }
            D::Text { x, y, size, text, letter_spacing, .. } => {
                let w = text.chars().count() as f32 * (size * 0.62 + letter_spacing.abs());
                contains(&Rect::new(*x, *y - size, w, size * 1.3), p)
            }
            D::Line { x0, y0, x1, y1, width, .. } => {
                contains(&Rect::new(x0.min(*x1) - width, y0.min(*y1) - width, (x0 - x1).abs() + 2.0 * width, (y0 - y1).abs() + 2.0 * width), p)
            }
            // Effects over the button (a filter, a blend, a backdrop blur)
            // alter what is shown there: count them as painting.
            D::Filtered { bounds, .. } | D::Blended { bounds, .. } => contains(bounds, p),
            D::BackdropFilter { rect, .. } => contains(rect, p),
            // A 3D group later in paint order is not projected here (its
            // items are in its own space); it is taken as not covering.
            _ => false,
        }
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
        unsure: false,
    };
    w.items(items);
    w.found && w.visible && !w.unsure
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
        // A layer with no opacity covers nothing.
        items.push(D::PushLayer(Rect::new(0.0, 0.0, 300.0, 300.0)));
        items.push(D::Rect { rect: Rect::new(0.0, 0.0, 300.0, 300.0), color: Color::rgb(255, 255, 255), radius: 0.0 });
        items.push(D::PopLayer(0.0));
        assert!(blocked_button_visible(&items, content, centre, centre));
    }
}
