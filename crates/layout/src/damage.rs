//! Damage between two display lists: the device-space rectangles that
//! must be repainted to turn a frame of `old` into a frame of `new`.
//!
//! The lists are compared item by item; the common prefix and suffix are
//! skipped and the bounds of the differing items (in both lists) are
//! mapped through the translations / fixed layers active at their
//! position. Anything that cannot be bounded cheaply (non-translation
//! transforms around a change) asks for a full repaint.

use crate::display_list::{DisplayItem, DisplayList};
use rabbithole_gfx::Rect;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Are two items identical for painting purposes?
pub(crate) fn item_eq(a: &DisplayItem, b: &DisplayItem) -> bool {
    use DisplayItem as D;
    match (a, b) {
        (D::Rect { rect: r1, color: c1, radius: q1 }, D::Rect { rect: r2, color: c2, radius: q2 }) => r1 == r2 && c1 == c2 && q1 == q2,
        (D::RectRadii { rect: r1, radii: q1, paint: p1 }, D::RectRadii { rect: r2, radii: q2, paint: p2 }) => r1 == r2 && q1 == q2 && p1 == p2,
        (D::Border { rect: r1, widths: w1, colors: c1, styles: s1, radii: q1 }, D::Border { rect: r2, widths: w2, colors: c2, styles: s2, radii: q2 }) => {
            r1 == r2 && w1 == w2 && c1 == c2 && s1 == s2 && q1 == q2
        }
        (
            D::BoxShadow { rect: r1, radii: q1, offset: o1, blur: b1, spread: s1, color: c1, inset: i1 },
            D::BoxShadow { rect: r2, radii: q2, offset: o2, blur: b2, spread: s2, color: c2, inset: i2 },
        ) => r1 == r2 && q1 == q2 && o1 == o2 && b1 == b2 && s1 == s2 && c1 == c2 && i1 == i2,
        (
            D::Text { x: x1, y: y1, font: f1, size: z1, color: c1, text: t1, letter_spacing: l1, word_spacing: w1, shadows: h1, stroke: g1, small_caps: s1, oblique: o1 },
            D::Text { x: x2, y: y2, font: f2, size: z2, color: c2, text: t2, letter_spacing: l2, word_spacing: w2, shadows: h2, stroke: g2, small_caps: s2, oblique: o2 },
        ) => w1 == w2 && x1 == x2 && y1 == y2 && f1 == f2 && z1 == z2 && c1 == c2 && t1 == t2 && l1 == l2 && h1 == h2 && g1 == g2 && s1 == s2 && o1 == o2,
        (D::Image { rect: r1, src: s1, image: i1, opacity: o1, zoom: z1, pixelated: p1 }, D::Image { rect: r2, src: s2, image: i2, opacity: o2, zoom: z2, pixelated: p2 }) => {
            r1 == r2 && s1 == s2 && D::same_image_pixels(i1, *z1, i2, *z2) && o1 == o2 && p1 == p2
        }
        (
            D::ImageTiled { image: i1, area: a1, origin: g1, tile: t1, repeat_x: x1, repeat_y: y1, opacity: o1, zoom: z1, pixelated: p1 },
            D::ImageTiled { image: i2, area: a2, origin: g2, tile: t2, repeat_x: x2, repeat_y: y2, opacity: o2, zoom: z2, pixelated: p2 },
        ) => D::same_image_pixels(i1, *z1, i2, *z2) && a1 == a2 && g1 == g2 && t1 == t2 && x1 == x2 && y1 == y2 && o1 == o2 && p1 == p2,
        (D::Line { x0: a0, y0: b0, x1: a1, y1: b1, width: w1, color: c1, style: s1 }, D::Line { x0: a2, y0: b2, x1: a3, y1: b3, width: w2, color: c2, style: s2 }) => {
            a0 == a2 && b0 == b2 && a1 == a3 && b1 == b3 && w1 == w2 && c1 == c2 && s1 == s2
        }
        (D::PushClip(a), D::PushClip(b)) => a == b,
        (D::PushClipRounded(a, q1), D::PushClipRounded(b, q2)) => a == b && q1 == q2,
        (D::PushClipPath { bounds: a, clip: p1, anchor: o1 }, D::PushClipPath { bounds: b, clip: p2, anchor: o2 }) => {
            a == b && o1 == o2 && p1.same(p2)
        }
        (D::PopClip, D::PopClip) | (D::PopTransform, D::PopTransform) | (D::PushFixed, D::PushFixed) | (D::PopFixed, D::PopFixed) => true,
        (D::PushTransform(a), D::PushTransform(b)) => a == b,
        (D::PushLayer(a), D::PushLayer(b)) => a == b,
        (D::PopLayer(a), D::PopLayer(b)) => a == b,
        (D::LayerBlend(a), D::LayerBlend(b)) => a == b,
        (D::LayerMask(a), D::LayerMask(b)) => nested_eq(a, b),
        (D::MaskComposite(a), D::MaskComposite(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|((i1, o1, l1), (i2, o2, l2))| o1 == o2 && l1 == l2 && nested_eq(i1, i2))
        }
        (D::Filtered { bounds: r1, filters: f1, items: i1, svg: s1 }, D::Filtered { bounds: r2, filters: f2, items: i2, svg: s2 }) => {
            r1 == r2 && f1 == f2 && same_svg(s1, s2) && nested_eq(i1, i2)
        }
        (D::BackdropFilter { rect: r1, radii: q1, filters: f1, svg: s1 }, D::BackdropFilter { rect: r2, radii: q2, filters: f2, svg: s2 }) => {
            r1 == r2 && q1 == q2 && f1 == f2 && same_svg(s1, s2)
        }
        (D::Blended { bounds: r1, mode: m1, opacity: o1, items: i1 }, D::Blended { bounds: r2, mode: m2, opacity: o2, items: i2 }) => {
            r1 == r2 && m1 == m2 && o1 == o2 && nested_eq(i1, i2)
        }
        (D::Isolated { bounds: r1, items: i1 }, D::Isolated { bounds: r2, items: i2 }) => r1 == r2 && nested_eq(i1, i2),
        _ => false,
    }
}

/// `url()` filter definitions are the same object (or both absent).
fn same_svg<T>(a: &Option<Arc<T>>, b: &Option<Arc<T>>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

/// Two item lists nested in a group (filter, blend, mask) paint the same
/// pixels. Animated images can change behind an unchanged `Arc`: never equal.
fn nested_eq(a: &[DisplayItem], b: &[DisplayItem]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| match y {
        DisplayItem::Image { image, .. } | DisplayItem::ImageTiled { image, .. } if image.is_animated() => false,
        _ => item_eq(x, y),
    })
}

/// Painted bounds of a drawing item in its local coordinates.
pub(crate) fn item_bounds(item: &DisplayItem) -> Option<Rect> {
    use DisplayItem as D;
    Some(match item {
        D::Rect { rect, .. } | D::RectRadii { rect, .. } | D::Border { rect, .. } | D::Image { rect, .. } => *rect,
        D::BoxShadow { rect, offset, blur, spread, .. } => {
            let e = blur.abs() * 2.0 + spread.abs() + offset.0.abs().max(offset.1.abs());
            Rect::new(rect.x - e, rect.y - e, rect.w + 2.0 * e, rect.h + 2.0 * e)
        }
        D::Text { x, y, size, text, letter_spacing, word_spacing, shadows, stroke, .. } => {
            // Generous: no glyph is wider than 1.5em plus spacing.
            let n = text.chars().count() as f32;
            let w = n * (size * 1.5 + letter_spacing.abs() + word_spacing.abs());
            let mut r = Rect::new(*x - size * 0.5, *y - size * 1.5, w + size, size * 2.3);
            if let Some(s) = stroke {
                let p = s.outset();
                r = r.inset(-p, -p, -p, -p);
            }
            for s in shadows {
                let e = s.blur.abs() * 2.0;
                let sr = r.translate(s.x, s.y);
                r = r.union(&Rect::new(sr.x - e, sr.y - e, sr.w + 2.0 * e, sr.h + 2.0 * e));
            }
            r
        }
        D::ImageTiled { area, .. } => *area,
        D::Line { x0, y0, x1, y1, width, .. } => {
            let (l, t) = (x0.min(*x1), y0.min(*y1));
            Rect::new(l - width, t - width, (x0 - x1).abs() + 2.0 * width, (y0 - y1).abs() + 2.0 * width)
        }
        D::PushLayer(r) | D::PushClip(r) | D::PushClipRounded(r, _) | D::PushClipPath { bounds: r, .. } => *r,
        D::Filtered { bounds, .. } | D::Isolated { bounds, .. } | D::Blended { bounds, .. } => *bounds,
        D::BackdropFilter { rect, filters, .. } => {
            let e = crate::filter::spread(filters);
            Rect::new(rect.x - e, rect.y - e, rect.w + 2.0 * e, rect.h + 2.0 * e)
        }
        _ => return None,
    })
}

/// Paint-state at a position in a list.
#[derive(Clone, Default)]
struct State {
    /// The pushed transforms, outermost first.
    transforms: Vec<rabbithole_gfx::Matrix>,
    fixed: bool,
    layers: Vec<Rect>,
}

impl State {
    fn step(&mut self, item: &DisplayItem) {
        use DisplayItem as D;
        match item {
            D::PushTransform(m) => self.transforms.push(*m),
            D::PopTransform => {
                self.transforms.pop();
            }
            D::PushFixed => self.fixed = true,
            D::PopFixed => self.fixed = false,
            D::PushLayer(r) => self.layers.push(*r),
            D::PopLayer(_) => {
                self.layers.pop();
            }
            _ => {}
        }
    }

    /// Map local bounds to device space (the bounding box under any 2D
    /// transforms; None only for a transform that cannot be applied).
    fn to_device(&self, r: Rect, scroll: (f32, f32)) -> Option<Rect> {
        let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        for t in &self.transforms {
            m = rabbithole_style::multiply_matrix(m, *t);
        }
        if !self.fixed {
            m = rabbithole_style::multiply_matrix([1.0, 0.0, 0.0, 1.0, -scroll.0, -scroll.1], m);
        }
        if m.iter().any(|v| !v.is_finite()) {
            return None;
        }
        Some(rabbithole_gfx::path::transform_rect_bounds(&m, r))
    }
}

/// Painted bounds of a balanced top-level run of items relative to
/// `scroll` (CSS px), if only translations apply and nothing in it is fixed.
pub fn run_bounds(items: &[DisplayItem], scroll: (f32, f32)) -> Option<Rect> {
    if items.iter().any(|i| matches!(i, DisplayItem::PushFixed)) {
        return None;
    }
    let mut out = Vec::new();
    if !range_damage(items, 0, items.len(), scroll, &mut out) {
        return None;
    }
    Some(out.into_iter().reduce(|a, b| a.union(&b)).unwrap_or(Rect::new(0.0, 0.0, 0.0, 0.0)))
}

/// Bounds of `items[from..to]` given the state before `from`.
fn range_damage(items: &[DisplayItem], from: usize, to: usize, scroll: (f32, f32), out: &mut Vec<Rect>) -> bool {
    let mut st = State::default();
    for it in &items[..from] {
        st.step(it);
    }
    // A changed item inside a layer changes the composite of the layer.
    for l in &st.layers {
        match st.to_device(*l, scroll) {
            Some(r) => out.push(r),
            None => return false,
        }
    }
    // A transform / clip / layer / fixed scope opened or closed inside the
    // range whose partner lies outside changes unchanged items too.
    let mut depth = 0i32;
    for it in &items[from..to] {
        use DisplayItem as D;
        match it {
            D::PushTransform(_) | D::PushClip(_) | D::PushClipRounded(..) | D::PushClipPath { .. } | D::PushLayer(_) | D::PushFixed => depth += 1,
            D::PopTransform | D::PopClip | D::PopLayer(_) | D::PopFixed => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return false;
    }
    for it in &items[from..to] {
        if let DisplayItem::PopLayer(_) = it {
            if let Some(l) = st.layers.last() {
                match st.to_device(*l, scroll) {
                    Some(r) => out.push(r),
                    None => return false,
                }
            }
        }
        if let DisplayItem::Transform3d(_) = it {
            return false;
        }
        st.step(it);
        if let Some(b) = item_bounds(it) {
            match st.to_device(b, scroll) {
                Some(r) => out.push(r),
                None => return false,
            }
        }
    }
    true
}

/// Device-space rectangles to repaint to go from a frame of `old` to one of
/// `new` at the same scroll position, or `None` for "repaint everything".
pub fn damage(old: &DisplayList, new: &DisplayList, scroll: (f32, f32)) -> Option<Vec<Rect>> {
    damage_by(&old.items, &new.items, scroll, item_eq)
}

/// [`damage`] between two runs of items (a layer of the plan, say) instead of
/// two whole lists. Rectangles are in the run's own space: viewport CSS px
/// for a fixed run, document CSS px less `scroll` for the others.
pub fn items_damage(old: &[DisplayItem], new: &[DisplayItem], scroll: (f32, f32)) -> Option<Vec<Rect>> {
    damage_by(old, new, scroll, item_eq)
}

/// Whether `items` (or a group inside them) draws a picture `shown_new` holds for.
fn has_picture(items: &[DisplayItem], shown_new: &dyn Fn(&rabbithole_gfx::Image) -> bool) -> bool {
    use DisplayItem as D;
    items.iter().any(|it| match it {
        D::Image { image, .. } | D::ImageTiled { image, .. } => shown_new(image),
        D::Filtered { items, .. } | D::Isolated { items, .. } | D::Blended { items, .. } | D::LayerMask(items) => has_picture(items, shown_new),
        D::MaskComposite(layers) => layers.iter().any(|(items, ..)| has_picture(items, shown_new)),
        D::Transform3d(g) => has_picture(&g.items, shown_new),
        _ => false,
    })
}

/// Device-space rectangles of the pictures of `list` for which `shown_new`
/// holds (an animated picture that changed its frame in place, behind the
/// same `Arc`): what to repaint when only those pictures changed.
///
/// - A picture inside a `filter`, blend or isolated group damages the whole
///   group (its bounds, grown by the filter's reach), since the group is
///   composited from its own offscreen pixels.
/// - Items that read what is painted below them (`backdrop-filter`, blend
///   modes) add their own rectangle when it meets the damage so far.
/// - `None` ("repaint everything") when a picture sits inside a 3D
///   transform or a mask, or a 3D blended plane could read the damage.
///
/// (A picture shared by several pages through one `Arc` advances for all of
/// them; each page repaints only after its own list reports it.)
pub fn picture_damage(list: &DisplayList, scroll: (f32, f32), shown_new: impl Fn(&rabbithole_gfx::Image) -> bool) -> Option<Vec<Rect>> {
    use DisplayItem as D;
    let shown_new: &dyn Fn(&rabbithole_gfx::Image) -> bool = &shown_new;
    let mut st = State::default();
    let mut out: Vec<Rect> = Vec::new();
    let meets = |out: &[Rect], r: &Rect| out.iter().any(|d| !d.intersect(r).is_empty());
    for it in &list.items {
        match it {
            D::Image { image, .. } | D::ImageTiled { image, .. } if shown_new(image) => {
                for l in &st.layers {
                    out.push(st.to_device(*l, scroll)?);
                }
                out.push(st.to_device(item_bounds(it)?, scroll)?);
            }
            D::Filtered { bounds, filters, items, .. } if has_picture(items, shown_new) => {
                let e = crate::filter::spread(filters);
                for l in &st.layers {
                    out.push(st.to_device(*l, scroll)?);
                }
                out.push(st.to_device(Rect::new(bounds.x - e, bounds.y - e, bounds.w + 2.0 * e, bounds.h + 2.0 * e), scroll)?);
            }
            D::Isolated { bounds, items } | D::Blended { bounds, items, .. } if has_picture(items, shown_new) => {
                for l in &st.layers {
                    out.push(st.to_device(*l, scroll)?);
                }
                out.push(st.to_device(*bounds, scroll)?);
            }
            D::Blended { bounds, .. } => {
                let r = st.to_device(*bounds, scroll)?;
                if meets(&out, &r) {
                    out.push(r);
                }
            }
            D::BackdropFilter { rect, filters, .. } => {
                let e = crate::filter::spread(filters);
                let r = st.to_device(Rect::new(rect.x - e, rect.y - e, rect.w + 2.0 * e, rect.h + 2.0 * e), scroll)?;
                if meets(&out, &r) {
                    out.push(r);
                }
            }
            D::LayerBlend(_) => {
                // Blends the layer being closed with what is below it.
                if let Some(l) = st.layers.last() {
                    let r = st.to_device(*l, scroll)?;
                    if meets(&out, &r) {
                        out.push(r);
                    }
                }
            }
            D::LayerMask(items) if has_picture(items, shown_new) => return None,
            D::MaskComposite(_) if has_picture(std::slice::from_ref(it), shown_new) => return None,
            D::Transform3d(g) => {
                if has_picture(&g.items, shown_new) || (g.blend != 0 && !out.is_empty()) {
                    return None;
                }
            }
            _ => {}
        }
        st.step(it);
    }
    let rects: Vec<Rect> = out.into_iter().map(|r| Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0)).collect();
    Some(merge_rects(rects))
}

/// Diagnostics: where two lists differ and why [`damage`] gives up.
pub fn diagnose(old: &DisplayList, new: &DisplayList, scroll: (f32, f32)) -> String {
    let (a, b) = (&old.items, &new.items);
    let n = a.len().min(b.len());
    let mut pre = 0;
    while pre < n && item_eq(&a[pre], &b[pre]) {
        pre += 1;
    }
    let mut suf = 0;
    while suf < n - pre && item_eq(&a[a.len() - 1 - suf], &b[b.len() - 1 - suf]) {
        suf += 1;
    }
    let name = |i: Option<&DisplayItem>| i.map_or(String::new(), |i| format!("{i:?}").chars().take_while(|c| c.is_alphanumeric()).collect());
    let (mut x, mut y) = (Vec::new(), Vec::new());
    let ok_a = balanced(a, pre, a.len() - suf).is_some_and(|(f, t)| range_damage(a, f, t, scroll, &mut x));
    let ok_b = balanced(b, pre, b.len() - suf).is_some_and(|(f, t)| range_damage(b, f, t, scroll, &mut y));
    format!("old={} new={} pre={pre} suf={suf} first_old={} first_new={} bounded_old={ok_a} bounded_new={ok_b}", a.len(), b.len(), name(a.get(pre)), name(b.get(pre)))
}

/// A static filtered subtree around a sibling of a video need not expand
/// the repaint to the whole group on every decoded frame. URL filters
/// and items with external paint state retain the conservative fallback.
pub fn video_damage(old: &DisplayList, new: &DisplayList, scroll: (f32, f32)) -> Option<Vec<Rect>> {
    fn equal(a: &DisplayItem, b: &DisplayItem) -> bool {
        use DisplayItem as D;
        match (a, b) {
            (D::Filtered { bounds: x, filters: fx, items: xs, svg: None },
             D::Filtered { bounds: y, filters: fy, items: ys, svg: None }) =>
                x == y && fx == fy && xs.len() == ys.len() && xs.iter().zip(ys).all(|(a, b)| equal(a, b)),
            (D::Image { image, .. } | D::ImageTiled { image, .. }, _) if image.is_animated() => false,
            _ => item_eq(a, b),
        }
    }
    damage_by(&old.items, &new.items, scroll, equal)
}

fn damage_by(a: &[DisplayItem], b: &[DisplayItem], scroll: (f32, f32), equal: impl Fn(&DisplayItem, &DisplayItem) -> bool) -> Option<Vec<Rect>> {
    let n = a.len().min(b.len());
    let mut pre = 0;
    while pre < n && equal(&a[pre], &b[pre]) {
        pre += 1;
    }
    if pre == a.len() && pre == b.len() {
        return Some(Vec::new());
    }
    let mut suf = 0;
    while suf < n - pre && equal(&a[a.len() - 1 - suf], &b[b.len() - 1 - suf]) {
        suf += 1;
    }
    // One picture replaced by another of the same size and place (a video
    // frame, an iframe's raster): only the pixels that differ.
    if a.len() - suf == pre + 1 && b.len() - suf == pre + 1 {
        if let Some(area) = changed_picture_area(a, b, pre, scroll) {
            return Some(area.map(|r| merge_rects(vec![Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0)])).unwrap_or_default());
        }
    }
    // Lists of one length whose scopes all match differ in single items
    // (images arriving, text updates): damage is just those items, not
    // everything between the first and the last.
    if a.len() == b.len() {
        if let Some(rects) = pairwise_damage(a, b, scroll, &equal) {
            let rects: Vec<Rect> = rects.into_iter().map(|r| Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0)).collect();
            return Some(merge_rects(rects));
        }
    }
    let mut out = Vec::new();
    // Changes at several places of the list (an image arriving near the
    // viewport, a filtered one far below, painted in a later group) are
    // separate runs: one run from the first to the last would cover the
    // page in between. Each run that opens or closes a scope outside it
    // grows to the whole enclosing scope.
    for (af, at, bf, bt) in changed_runs(a, b, pre, suf, &equal) {
        let (Some((af, at)), Some((bf, bt))) = (balanced(a, af, at), balanced(b, bf, bt)) else { return None };
        if !range_damage(a, af, at, scroll, &mut out) || !range_damage(b, bf, bt, scroll, &mut out) {
            return None;
        }
    }
    // Anti-aliasing margin, then merge into a few rectangles.
    let rects: Vec<Rect> = out.into_iter().map(|r| Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0)).collect();
    Some(merge_rects(rects))
}

/// Items that must match again, and the furthest each list is searched for
/// them, before two differing places count as separate changes.
const RESYNC_RUN: usize = 8;
const RESYNC_SKIP: usize = 64;

/// The runs `(old from, old to, new from, new to)` where two lists differ
/// between their common prefix and suffix. Insertions, removals and
/// replacements of a few items apart make separate runs, so the items
/// between them stay out of the damage. Nothing found to line the lists up
/// again: the rest is one run.
fn changed_runs(a: &[DisplayItem], b: &[DisplayItem], pre: usize, suf: usize, equal: &impl Fn(&DisplayItem, &DisplayItem) -> bool) -> Vec<(usize, usize, usize, usize)> {
    let (a_end, b_end) = (a.len() - suf, b.len() - suf);
    let mut runs = Vec::new();
    let (mut i, mut j) = (pre, pre);
    loop {
        while i < a_end && j < b_end && equal(&a[i], &b[j]) {
            i += 1;
            j += 1;
        }
        if i >= a_end && j >= b_end {
            break;
        }
        // The smallest skip that lines the lists up again: the ends of the
        // differing range, or RESYNC_RUN items that are equal.
        let mut next = None;
        'search: for skip in 1..=RESYNC_SKIP {
            for di in 0..=skip {
                let (ii, jj) = (i + di, j + skip - di);
                if ii > a_end || jj > b_end {
                    continue;
                }
                if ii == a_end && jj == b_end || (ii + RESYNC_RUN <= a.len() && jj + RESYNC_RUN <= b.len() && (0..RESYNC_RUN).all(|k| equal(&a[ii + k], &b[jj + k]))) {
                    next = Some((ii, jj));
                    break 'search;
                }
            }
        }
        let (ii, jj) = next.unwrap_or((a_end, b_end));
        runs.push((i, ii, j, jj));
        (i, j) = (ii, jj);
    }
    runs
}

/// Bounds of the items that differ between two equally long lists whose
/// scope structure is the same (None: a scope item or a group differs).
fn pairwise_damage(a: &[DisplayItem], b: &[DisplayItem], scroll: (f32, f32), equal: &impl Fn(&DisplayItem, &DisplayItem) -> bool) -> Option<Vec<Rect>> {
    use DisplayItem as D;
    let mut st = State::default();
    let mut out = Vec::new();
    for (x, y) in a.iter().zip(b) {
        if equal(x, y) {
            st.step(x);
            continue;
        }
        let leaf = |i: &DisplayItem| !opens(i) && !closes(i) && !matches!(i, D::Transform3d(_) | D::LayerMask(_) | D::MaskComposite(_) | D::LayerBlend(_));
        if !leaf(x) || !leaf(y) {
            return None;
        }
        let (bx, by) = (item_bounds(x)?, item_bounds(y)?);
        for l in &st.layers {
            out.push(st.to_device(*l, scroll)?);
        }
        out.push(st.to_device(bx, scroll)?);
        out.push(st.to_device(by, scroll)?);
    }
    Some(out)
}

fn opens(i: &DisplayItem) -> bool {
    use DisplayItem as D;
    matches!(i, D::PushTransform(_) | D::PushClip(_) | D::PushClipRounded(..) | D::PushClipPath { .. } | D::PushLayer(_) | D::PushFixed)
}

fn closes(i: &DisplayItem) -> bool {
    use DisplayItem as D;
    matches!(i, D::PopTransform | D::PopClip | D::PopLayer(_) | D::PopFixed)
}

/// `items[from..to]` widened to a run whose scopes are all opened and
/// closed inside it (None: cannot be balanced).
fn balanced(items: &[DisplayItem], from: usize, to: usize) -> Option<(usize, usize)> {
    let (mut depth, mut unmatched_closes) = (0i64, 0usize);
    for it in &items[from..to] {
        if opens(it) {
            depth += 1;
        } else if closes(it) {
            if depth == 0 { unmatched_closes += 1 } else { depth -= 1 }
        }
    }
    let mut unmatched_opens = depth as usize;
    let (mut f, mut t) = (from, to);
    let mut nest = 0usize;
    while unmatched_closes > 0 {
        f = f.checked_sub(1)?;
        if closes(&items[f]) {
            nest += 1;
        } else if opens(&items[f]) {
            if nest > 0 { nest -= 1 } else { unmatched_closes -= 1 }
        }
    }
    nest = 0;
    while unmatched_opens > 0 {
        let it = items.get(t)?;
        t += 1;
        if opens(it) {
            nest += 1;
        } else if closes(it) {
            if nest > 0 { nest -= 1 } else { unmatched_opens -= 1 }
        }
    }
    Some((f, t))
}

/// Merge damage rectangles into a few (every pass over the display list
/// costs a full item walk, so fewer, slightly larger regions win).
pub fn merge_rects(rects: Vec<Rect>) -> Vec<Rect> {
    let mut rects: Vec<Rect> = rects.into_iter().filter(|r| r.w > 0.0 && r.h > 0.0).collect();
    if rects.is_empty() {
        return rects;
    }
    rects.sort_by(|p, q| p.y.partial_cmp(&q.y).unwrap_or(std::cmp::Ordering::Equal));
    let mut merged: Vec<Rect> = Vec::new();
    for r in rects {
        match merged.last_mut() {
            Some(m) if !m.intersect(&r).is_empty() || (r.y <= m.bottom() + 8.0 && (m.union(&r).w * m.union(&r).h) < 1.5 * (m.w * m.h + r.w * r.h)) => {
                *m = m.union(&r);
            }
            _ => merged.push(r),
        }
    }
    let all = merged.iter().skip(1).fold(merged[0], |acc, r| acc.union(r));
    let sum: f32 = merged.iter().map(|r| r.w * r.h).sum();
    if merged.len() > 4 && all.w * all.h < 2.0 * sum || merged.len() > 16 {
        merged = vec![all];
    }
    merged
}


/// The device-space area of `old[at]` that shows different pixels in
/// `new[at]`, when both are the same picture drawn the same way with only
/// its pixels replaced (outer None: not that case, or not cheaply bounded;
/// inner None: the pixels are the same).
fn changed_picture_area(old: &[DisplayItem], new: &[DisplayItem], at: usize, scroll: (f32, f32)) -> Option<Option<Rect>> {
    use DisplayItem as D;
    let (D::Image { rect: r1, src: s1, image: i1, opacity: o1, pixelated: p1, .. }, D::Image { rect: r2, src: s2, image: i2, opacity: o2, pixelated: p2, .. }) = (&old[at], &new[at]) else { return None };
    if r1 != r2 || s1 != s2 || o1 != o2 || p1 != p2 || (i1.width, i1.height) != (i2.width, i2.height) || i1.rgba.len() != i2.rgba.len()
        || i1.is_animated() || i2.is_animated() || i1.vector.is_some() || i2.vector.is_some() || s1.w <= 0.0 || s1.h <= 0.0 {
        return None;
    }
    let mut st = State::default();
    for it in &old[..at] {
        st.step(it);
    }
    if !st.layers.is_empty() {
        return None;
    }
    let (w, h) = (i1.width as usize, i1.height as usize);
    if i1.rgba.len() != w * h * 4 || w == 0 {
        return None;
    }
    let row = w * 4;
    let (mut y0, mut y1, mut x0, mut x1) = (usize::MAX, 0usize, usize::MAX, 0usize);
    for y in 0..h {
        let (a, b) = (&i1.rgba[y * row..(y + 1) * row], &i2.rgba[y * row..(y + 1) * row]);
        if a == b {
            continue;
        }
        // First and last differing 32-byte blocks, then their pixels.
        let first = a.chunks(32).zip(b.chunks(32)).position(|(p, q)| p != q).unwrap_or(0) * 32;
        let last_chunk = a.chunks(32).zip(b.chunks(32)).rposition(|(p, q)| p != q).unwrap_or(0);
        let last = (last_chunk * 32 + 32).min(row);
        y0 = y0.min(y);
        y1 = y;
        x0 = x0.min(first / 4);
        x1 = x1.max(last.div_ceil(4));
    }
    if y0 == usize::MAX {
        return Some(None);
    }
    // Source pixels -> destination, one source pixel of margin for sampling.
    let (kx, ky) = (r1.w / s1.w, r1.h / s1.h);
    let margin = 1.0;
    let dest = Rect::new(
        r1.x + (s1.x + x0 as f32 - margin) * kx,
        r1.y + (s1.y + y0 as f32 - margin) * ky,
        ((x1 - x0) as f32 + 2.0 * margin) * kx,
        ((y1 - y0 + 1) as f32 + 2.0 * margin) * ky,
    );
    st.to_device(dest.intersect(r1), scroll).map(Some)
}

#[cfg(test)]
mod picture_tests {
    use super::*;
    use rabbithole_gfx::Image;

    #[test]
    fn changing_the_vector_viewport_damages_the_existing_destination() {
        use rabbithole_gfx::{image::{Vector, VectorRender}, Point};
        struct Probe;
        impl VectorRender for Probe {
            fn render(&self, _: f32, _: f32, _: f32) -> Option<Image> { None }
        }
        let mut image = Image::new(1, 1, vec![0; 4]);
        image.vector = Some(Arc::new(Vector::new(None, None, None, Box::new(Probe))));
        let image = Arc::new(image);
        let rect = Rect::new(10.0, 20.0, 40.0, 20.0);
        let src = Rect::new(0.0, 0.0, 1.0, 1.0);
        let items = |zoom| [
            DisplayItem::Image { rect, src, image: image.clone(), opacity: 1.0, zoom, pixelated: false },
            DisplayItem::ImageTiled {
                image: image.clone(), area: rect, origin: Point { x: 10.0, y: 20.0 }, tile: (10.0, 10.0),
                repeat_x: true, repeat_y: true, opacity: 1.0, zoom, pixelated: false,
            },
        ];
        for (old, new) in items(1.0).into_iter().zip(items(2.0)) {
            let old = [old];
            assert!(items_damage(&old, &old, (0.0, 0.0)).unwrap().is_empty());
            let damage = items_damage(&old, &[new], (0.0, 0.0)).unwrap();
            assert_eq!(damage.len(), 1);
            assert_eq!(damage[0].intersect(&rect), rect);
        }
    }

    fn list(image: Image) -> DisplayList {
        let mut l = DisplayList::default();
        l.items.push(DisplayItem::Rect { rect: Rect::new(0.0, 0.0, 100.0, 100.0), color: rabbithole_gfx::Color::WHITE, radius: 0.0 });
        l.items.push(DisplayItem::Image { rect: Rect::new(10.0, 20.0, 40.0, 20.0), src: Rect::new(0.0, 0.0, 80.0, 40.0), image: Arc::new(image), opacity: 1.0, zoom: 1.0, pixelated: false });
        l.items.push(DisplayItem::Rect { rect: Rect::new(0.0, 90.0, 100.0, 10.0), color: rabbithole_gfx::Color::WHITE, radius: 0.0 });
        l
    }

    fn picture(changed: Option<(usize, usize, usize, usize)>) -> Image {
        let mut px = vec![200u8; 80 * 40 * 4];
        if let Some((x0, y0, x1, y1)) = changed {
            for y in y0..y1 {
                for x in x0..x1 {
                    px[(y * 80 + x) * 4] = 7;
                }
            }
        }
        Image::new(80, 40, px)
    }

    #[test]
    fn a_replaced_picture_damages_only_the_pixels_that_changed() {
        let old = list(picture(None));
        let new = list(picture(Some((40, 10, 60, 30))));
        let d = damage(&old, &new, (0.0, 0.0)).expect("bounded");
        assert_eq!(d.len(), 1);
        // Source pixels 40..60 x 10..30 are drawn at half size from (10, 20).
        let r = d[0];
        assert!(r.x <= 30.0 && r.right() >= 40.0 && r.y <= 25.0 && r.bottom() >= 35.0, "{r:?}");
        assert!(r.w < 25.0 && r.h < 17.0, "tighter than the whole picture: {r:?}");
        // Identical pixels in a new image: nothing to repaint.
        assert_eq!(damage(&old, &list(picture(None)), (0.0, 0.0)).unwrap(), Vec::<Rect>::new());
    }
}

#[cfg(test)]
mod filtered_tests {
    use super::*;
    use rabbithole_gfx::Color;
    use rabbithole_style::FilterOp;

    fn rect(y: f32) -> DisplayItem {
        DisplayItem::Rect { rect: Rect::new(0.0, y, 100.0, 50.0), color: Color::WHITE, radius: 0.0 }
    }

    fn list(tail_y: f32) -> DisplayList {
        let mut l = DisplayList::default();
        l.items.push(rect(0.0));
        l.items.push(DisplayItem::Filtered { bounds: Rect::new(0.0, 100.0, 100.0, 400.0), filters: vec![FilterOp::Blur(24.0)], items: vec![rect(100.0)], svg: None });
        l.items.push(rect(600.0));
        l.items.push(DisplayItem::Isolated { bounds: Rect::new(0.0, 700.0, 100.0, 50.0), items: vec![rect(700.0)] });
        l.items.push(rect(tail_y));
        l
    }

    /// Unchanged filtered / isolated groups are not damage: only the item
    /// that moved is repainted.
    #[test]
    fn unchanged_filtered_items_are_not_damage() {
        assert_eq!(damage(&list(900.0), &list(900.0), (0.0, 0.0)).unwrap(), Vec::<Rect>::new());
        let d = damage(&list(900.0), &list(950.0), (0.0, 0.0)).unwrap();
        assert!(d.iter().all(|r| r.y >= 890.0), "{d:?}");
        // A changed filter is damage over its bounds.
        let mut other = list(900.0);
        if let DisplayItem::Filtered { filters, .. } = &mut other.items[1] {
            *filters = vec![FilterOp::Blur(10.0)];
        }
        let d = damage(&list(900.0), &other, (0.0, 0.0)).unwrap();
        assert!(d.iter().any(|r| r.y <= 100.0 && r.bottom() >= 500.0), "{d:?}");
    }
}

#[cfg(test)]
mod scope_tests {
    use super::*;
    use rabbithole_gfx::Color;

    fn rect(y: f32) -> DisplayItem {
        DisplayItem::Rect { rect: Rect::new(0.0, y, 100.0, 50.0), color: Color::WHITE, radius: 0.0 }
    }

    #[test]
    fn text_outline_damage_covers_the_old_and_new_ink() {
        let run = |width, color| DisplayItem::Text {
            x: 100.0, y: 120.0, font: rabbithole_gfx::FontId(0), size: 12.0, color: Color::TRANSPARENT,
            text: "M".into(), letter_spacing: 0.0, word_spacing: 0.0, shadows: Box::default(),
            stroke: Some(crate::tree::GlyphStroke { width, color, first: false }),
            small_caps: false, oblique: false,
        };
        let old = [run(80.0, Color::BLACK)];
        for new in [[run(1.0, Color::BLACK)], [run(80.0, Color::WHITE)]] {
            let changed = items_damage(&old, &new, (0.0, 0.0)).expect("bounded");
            assert!(changed.iter().any(|r| r.x <= 60.0 && r.right() >= 140.0 && r.y <= 80.0 && r.bottom() >= 160.0));
        }
    }

    fn list(clip_h: f32) -> DisplayList {
        let mut l = DisplayList::default();
        l.items.push(rect(0.0));
        l.items.push(DisplayItem::PushClip(Rect::new(0.0, 100.0, 100.0, clip_h)));
        l.items.push(rect(100.0));
        l.items.push(DisplayItem::PopClip);
        l.items.push(rect(900.0));
        l
    }

    /// A changed scope opener (its closer is unchanged) damages the whole
    /// scope instead of giving up.
    #[test]
    fn a_changed_clip_damages_its_scope() {
        let d = damage(&list(200.0), &list(150.0), (0.0, 0.0)).expect("bounded");
        assert!(d.iter().any(|r| r.y <= 100.0 && r.bottom() >= 300.0), "{d:?}");
        assert!(d.iter().all(|r| r.bottom() < 500.0), "{d:?}");
    }

    fn scaled(color: Color) -> DisplayList {
        let mut l = DisplayList::default();
        l.items.push(rect(0.0));
        l.items.push(DisplayItem::PushTransform([2.0, 0.0, 0.0, 2.0, 0.0, 0.0]));
        l.items.push(DisplayItem::Rect { rect: Rect::new(0.0, 100.0, 100.0, 50.0), color, radius: 0.0 });
        l.items.push(rect(300.0));
        l.items.push(DisplayItem::PopTransform);
        l.items.push(rect(2000.0));
        l
    }

    /// A changed item under a scaling transform is bounded in device space,
    /// and the unchanged items around it are left alone.
    #[test]
    fn a_changed_item_under_a_scale_is_bounded() {
        let d = damage(&scaled(Color::WHITE), &scaled(Color::BLACK), (0.0, 0.0)).expect("bounded");
        assert!(d.iter().any(|r| r.y <= 200.0 && r.bottom() >= 300.0 && r.right() >= 200.0), "{d:?}");
        assert!(d.iter().all(|r| r.bottom() < 400.0), "{d:?}");
    }
}

#[cfg(test)]
mod separate_change_tests {
    use super::*;
    use rabbithole_gfx::Color;

    fn rect(y: f32) -> DisplayItem {
        DisplayItem::Rect { rect: Rect::new(0.0, y, 100.0, 10.0), color: Color::WHITE, radius: 0.0 }
    }

    /// 40 rows, then 40 more painted later (as filtered items are); `first`
    /// and `second` add one extra item at the given row of each group.
    fn list(first: Option<usize>, second: Option<usize>) -> DisplayList {
        let mut l = DisplayList::default();
        for group in 0..2 {
            for row in 0..40 {
                l.items.push(rect((group * 1000 + row * 20) as f32));
                if (group == 0 && first == Some(row)) || (group == 1 && second == Some(row)) {
                    l.items.push(rect((group * 1000 + row * 20 + 5) as f32));
                }
            }
        }
        l
    }

    /// Items inserted far apart in the list are separate damage: the rows
    /// between them are not repainted.
    #[test]
    fn insertions_far_apart_do_not_damage_what_lies_between() {
        let d = damage(&list(None, None), &list(Some(35), Some(3)), (0.0, 0.0)).expect("bounded");
        assert!(!d.is_empty());
        let covered = |y: f32| d.iter().any(|r| r.y <= y && r.bottom() >= y);
        assert!(!covered(400.0) && !covered(1200.0), "unchanged rows between the changes: {d:?}");
        assert!(covered(705.0) && covered(1065.0), "{d:?}");
    }
}

/// Where an animated picture is painted, for the damage of one animation
/// step without comparing display lists (see [`AnimTable`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AnimSpace {
    /// Rectangles in document CSS px (transforms applied, scroll not).
    Page,
    /// Rectangles in viewport CSS px (inside a `position: fixed` group).
    Fixed,
    /// Inside the `position: sticky` box `list.sticky[i]`: its painted
    /// bounds move by the box's current displacement, read when the damage
    /// is asked for (it follows the scroll, the table does not).
    Sticky(usize),
    /// Not known cheaply (3D transform, mask, nested or mixed sticky/fixed
    /// scopes): the damage is the whole list diff.
    Unknown,
}

/// One painting of an animated picture: the rectangles it (and the layers
/// around it) can change.
#[derive(Debug, Clone)]
pub struct AnimUse {
    pub space: AnimSpace,
    pub rects: Vec<Rect>,
}

/// Side table of a display list: for every animated image (identity: the
/// `Arc` pointer) where it is painted. Built in one pass over the list;
/// valid until the list is rebuilt or its images are swapped. A step of an
/// animation asks it for damage rectangles directly, with no clone of the
/// list and no diff.
#[derive(Debug, Default, Clone)]
pub struct AnimTable {
    images: Vec<Arc<rabbithole_gfx::Image>>,
    uses: HashMap<usize, Vec<AnimUse>>,
}

fn image_key(i: &Arc<rabbithole_gfx::Image>) -> usize {
    Arc::as_ptr(i) as *const u8 as usize
}

impl AnimTable {
    pub fn build(list: &DisplayList) -> AnimTable {
        let mut t = AnimTable::default();
        let sticky: HashMap<usize, usize> = list.sticky.iter().enumerate().filter(|(_, p)| p.port.is_none()).map(|(n, p)| (p.item, n)).collect();
        let mut st = State::default();
        // Per open transform: the sticky box it is, if any.
        let mut open: Vec<Option<usize>> = Vec::new();
        for (i, it) in list.items.iter().enumerate() {
            use DisplayItem as D;
            match it {
                D::PushTransform(_) => open.push(sticky.get(&i).copied()),
                D::PopTransform => {
                    open.pop();
                }
                _ => {}
            }
            let sticks: Vec<usize> = open.iter().flatten().copied().collect();
            match it {
                D::Image { image, .. } | D::ImageTiled { image, .. } => {
                    if image.is_animated() {
                        let b = item_bounds(it).unwrap_or_default();
                        t.add(&st, &sticks, image, vec![b], false);
                    }
                }
                D::Filtered { items, .. } | D::Blended { items, .. } | D::Isolated { items, .. } => {
                    let b = item_bounds(it).unwrap_or_default();
                    t.nested(&st, &sticks, items, b, false);
                }
                D::Transform3d(g) => t.nested(&st, &sticks, &g.items, Rect::default(), true),
                D::LayerMask(items) => t.nested(&st, &sticks, items, Rect::default(), true),
                D::MaskComposite(parts) => {
                    for (items, _, _) in parts {
                        t.nested(&st, &sticks, items, Rect::default(), true);
                    }
                }
                _ => {}
            }
            st.step(it);
        }
        t
    }

    fn nested(&mut self, st: &State, sticks: &[usize], items: &[DisplayItem], group: Rect, unknown: bool) {
        for it in items {
            use DisplayItem as D;
            match it {
                D::Image { image, .. } | D::ImageTiled { image, .. } => {
                    if image.is_animated() {
                        self.add(st, sticks, image, vec![group], unknown);
                    }
                }
                D::Filtered { items, .. } | D::Blended { items, .. } | D::Isolated { items, .. } => self.nested(st, sticks, items, group, unknown),
                D::Transform3d(g) => self.nested(st, sticks, &g.items, group, true),
                D::LayerMask(items) => self.nested(st, sticks, items, group, true),
                D::MaskComposite(parts) => {
                    for (items, _, _) in parts {
                        self.nested(st, sticks, items, group, true);
                    }
                }
                _ => {}
            }
        }
    }

    /// `local`: the bounds in the coordinates of the current scope (the
    /// layers around it are added here).
    fn add(&mut self, st: &State, sticks: &[usize], image: &Arc<rabbithole_gfx::Image>, local: Vec<Rect>, unknown: bool) {
        let mut local = local;
        local.extend(st.layers.iter().copied());
        let space = if unknown || sticks.len() > 1 || (sticks.len() == 1 && (st.fixed || st.transforms.len() != 1 || !st.layers.is_empty())) {
            AnimSpace::Unknown
        } else if let Some(&n) = sticks.first() {
            AnimSpace::Sticky(n)
        } else if st.fixed {
            AnimSpace::Fixed
        } else {
            AnimSpace::Page
        };
        let mut rects = Vec::new();
        let mut space = space;
        if space != AnimSpace::Unknown {
            for r in local {
                if r.w <= 0.0 && r.h <= 0.0 {
                    continue;
                }
                match st.to_device(r, (0.0, 0.0)) {
                    Some(d) => rects.push(d),
                    None => space = AnimSpace::Unknown,
                }
            }
        }
        if !self.uses.contains_key(&image_key(image)) {
            self.images.push(image.clone());
        }
        self.uses.entry(image_key(image)).or_default().push(AnimUse { space, rects });
    }

    /// The animated images of the list (to freeze their frames for a paint).
    pub fn images(&self) -> &[Arc<rabbithole_gfx::Image>] {
        &self.images
    }

    pub fn is_empty(&self) -> bool {
        self.images.is_empty()
    }

    /// Every painting of `image` has a known place.
    pub fn bounded(&self, image: &Arc<rabbithole_gfx::Image>) -> bool {
        self.uses.get(&image_key(image)).is_some_and(|u| u.iter().all(|u| u.space != AnimSpace::Unknown))
    }

    /// Rectangles (CSS px, relative to `scroll` like [`damage`]) that
    /// repaint every painting of the images `stepped`; `None` when one has
    /// no known place (repaint everything).
    pub fn damage(&self, stepped: &HashSet<usize>, list: &DisplayList, scroll: (f32, f32)) -> Option<Vec<Rect>> {
        let mut out = Vec::new();
        for key in stepped {
            for u in self.uses.get(key)? {
                match u.space {
                    AnimSpace::Page => out.extend(u.rects.iter().map(|r| r.translate(-scroll.0, -scroll.1))),
                    AnimSpace::Fixed => out.extend(u.rects.iter().copied()),
                    AnimSpace::Sticky(n) => {
                        let p = list.sticky.get(n)?;
                        // Where the box is painted now: its bounds (before the
                        // displacement) moved by the current PushTransform.
                        let DisplayItem::PushTransform(m) = list.items.get(p.item)? else { return None };
                        out.push(p.bounds.translate(m[4] - scroll.0, m[5] - scroll.1));
                    }
                    AnimSpace::Unknown => return None,
                }
            }
        }
        let rects: Vec<Rect> = out.into_iter().map(|r| Rect::new(r.x - 2.0, r.y - 2.0, r.w + 4.0, r.h + 4.0)).collect();
        Some(merge_rects(rects))
    }
}

/// Image keys (see [`AnimTable`]) are `Arc` pointers.
pub fn anim_key(image: &Arc<rabbithole_gfx::Image>) -> usize {
    image_key(image)
}

#[cfg(test)]
mod anim_table_tests {
    use super::*;
    use rabbithole_gfx::image::AnimFrame;
    use rabbithole_gfx::Color;

    fn gif() -> Arc<rabbithole_gfx::Image> {
        let mut i = rabbithole_gfx::Image::new(2, 2, vec![0; 16]);
        i.anim = Some(Arc::new(rabbithole_gfx::image::Animation::new(
            vec![AnimFrame { rgba: vec![0; 16], delay_ms: 50 }, AnimFrame { rgba: vec![255; 16], delay_ms: 50 }],
            0,
        )));
        Arc::new(i)
    }

    fn pic(image: &Arc<rabbithole_gfx::Image>, x: f32, y: f32) -> DisplayItem {
        DisplayItem::Image { rect: Rect::new(x, y, 60.0, 40.0), src: Rect::new(0.0, 0.0, 2.0, 2.0), image: image.clone(), opacity: 1.0, zoom: 1.0, pixelated: false }
    }

    fn list(items: Vec<DisplayItem>) -> DisplayList {
        DisplayList { items, ..Default::default() }
    }

    /// The table's rectangles cover what the list diff gives for a step.
    fn covers_the_diff(l: &DisplayList, image: &Arc<rabbithole_gfx::Image>, scroll: (f32, f32)) -> Vec<Rect> {
        let table = AnimTable::build(l);
        assert!(table.bounded(image), "{table:?}");
        let got = table.damage(&HashSet::from([anim_key(image)]), l, scroll).expect("bounded");
        let diff = damage(l, &l.clone(), scroll).expect("diff bounded");
        assert!(!diff.is_empty());
        for d in &diff {
            assert!(got.iter().any(|g| g.x <= d.x + 0.01 && g.y <= d.y + 0.01 && g.right() >= d.right() - 0.01 && g.bottom() >= d.bottom() - 0.01), "diff {d:?} not in {got:?}");
        }
        got
    }

    #[test]
    fn a_page_picture_has_its_document_rectangle() {
        let g = gif();
        let l = list(vec![DisplayItem::Rect { rect: Rect::new(0.0, 0.0, 10.0, 10.0), color: Color::WHITE, radius: 0.0 }, pic(&g, 5.0, 300.0)]);
        let got = covers_the_diff(&l, &g, (0.0, 200.0));
        assert_eq!(got.len(), 1);
        assert!((got[0].y - 98.0).abs() < 0.01, "{got:?}");
    }

    #[test]
    fn a_fixed_picture_does_not_follow_the_scroll() {
        let g = gif();
        let l = list(vec![DisplayItem::PushFixed, pic(&g, 0.0, 10.0), DisplayItem::PopFixed]);
        let got = covers_the_diff(&l, &g, (0.0, 500.0));
        assert!((got[0].y - 8.0).abs() < 0.01, "{got:?}");
    }

    #[test]
    fn a_transform_and_a_layer_widen_the_rectangle() {
        let g = gif();
        let layer = Rect::new(0.0, 0.0, 400.0, 400.0);
        let l = list(vec![DisplayItem::PushTransform([1.0, 0.0, 0.0, 1.0, 100.0, 50.0]), DisplayItem::PushLayer(layer), pic(&g, 0.0, 0.0), DisplayItem::PopLayer(0.5), DisplayItem::PopTransform]);
        let got = covers_the_diff(&l, &g, (0.0, 0.0));
        assert!(got.iter().any(|r| r.x <= 100.0 && r.right() >= 500.0 && r.bottom() >= 450.0), "the layer is damaged too: {got:?}");
    }

    #[test]
    fn a_picture_inside_a_filtered_group_damages_the_group() {
        let g = gif();
        let l = list(vec![DisplayItem::Filtered { bounds: Rect::new(10.0, 10.0, 200.0, 100.0), filters: Vec::new(), items: vec![pic(&g, 20.0, 20.0)], svg: None }]);
        let table = AnimTable::build(&l);
        let got = table.damage(&HashSet::from([anim_key(&g)]), &l, (0.0, 0.0)).expect("bounded");
        assert!(got[0].w >= 200.0 && got[0].h >= 100.0, "{got:?}");
    }

    #[test]
    fn two_uses_of_one_picture_both_count_and_an_unknown_image_asks_for_the_diff() {
        let g = gif();
        let h = gif();
        let l = list(vec![pic(&g, 0.0, 0.0), pic(&g, 0.0, 500.0), pic(&h, 0.0, 900.0)]);
        let table = AnimTable::build(&l);
        let got = table.damage(&HashSet::from([anim_key(&g)]), &l, (0.0, 0.0)).expect("bounded");
        assert_eq!(got.len(), 2, "both uses of one image: {got:?}");
        assert_eq!(table.images().len(), 2);
        assert!(table.damage(&HashSet::from([12345usize]), &l, (0.0, 0.0)).is_none(), "an unknown image asks for the full diff");
    }
}
