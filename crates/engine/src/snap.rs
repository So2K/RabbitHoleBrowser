//! CSS Scroll Snap 1 for scrolls made by script (`scrollTo`, `scrollBy`,
//! `scrollTop = ...`, `scrollIntoView`): the position asked for moves to
//! the closest snap position of the scroll container. User scrolling
//! (wheel, touch, keys) keeps its own paths.

use crate::{scrolling_area, Page};
use rabbithole_dom::NodeId;
use std::hash::{Hash, Hasher};
use rabbithole_style::props::keyword_props;
use rabbithole_style::{ComputedStyle, Direction, Position};

/// A proximity container snaps only when the closest snap position is
/// within this share of the snapport (as Chromium does).
const PROXIMITY: f32 = 1.0 / 3.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Align {
    None,
    Start,
    End,
    Center,
}

/// One snap area on one axis, in scroll content coordinates: its
/// (margin-expanded) edges and alignment.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AreaAxis {
    pub lo: f32,
    pub hi: f32,
    pub align: Align,
    /// `scroll-snap-stop: always`.
    pub stop: bool,
}

/// `scroll-snap-type` of a style: (snaps x, snaps y, mandatory).
pub(crate) fn snap_type(style: &ComputedStyle) -> Option<(bool, bool, bool)> {
    let text = keyword_props::computed(style, "scroll-snap-type")?;
    let mut words = text.split_whitespace();
    let axis = words.next()?;
    if axis == "none" {
        return None;
    }
    let mandatory = words.next() == Some("mandatory");
    let vertical = style.writing_mode.is_vertical();
    let (x, y) = match axis {
        "x" => (true, false),
        "y" => (false, true),
        "both" => (true, true),
        "inline" => (!vertical, vertical),
        "block" => (vertical, !vertical),
        _ => return None,
    };
    Some((x, y, mandatory))
}

fn align_word(w: &str) -> Align {
    match w {
        "start" => Align::Start,
        "end" => Align::End,
        "center" => Align::Center,
        _ => Align::None,
    }
}

/// `scroll-snap-align` of an area, physical: (x, y).
fn snap_align(style: &ComputedStyle, container_vertical: bool, rtl: bool) -> (Align, Align) {
    let Some(text) = keyword_props::computed(style, "scroll-snap-align") else { return (Align::None, Align::None) };
    let mut words = text.split_whitespace();
    let block = align_word(words.next().unwrap_or("none"));
    let inline = words.next().map_or(block, align_word);
    let flip = |a: Align| match a {
        Align::Start if rtl => Align::End,
        Align::End if rtl => Align::Start,
        a => a,
    };
    let inline = flip(inline);
    if container_vertical { (block, inline) } else { (inline, block) }
}

/// The snap position on one axis closest to `desired`, or `desired` when
/// nothing applies. `port` is the snapport's size on the axis, `pad` its
/// start inset, `max` the largest scroll offset. `from` is the offset a
/// relative scroll (`scrollBy`) starts at: it has an intended direction,
/// and does not pass an area with `scroll-snap-stop: always`.
pub(crate) fn snap_axis(desired: f32, max: f32, port: f32, pad_start: f32, areas: &[AreaAxis], mandatory: bool, from: Option<f32>) -> f32 {
    // (position, distance to `desired`, stops a scroll passing it)
    let mut cands: Vec<(f32, f32, bool)> = Vec::new();
    for a in areas {
        let start = a.lo - pad_start;
        let end = a.hi - pad_start - port;
        let pos = match a.align {
            Align::None => continue,
            Align::Start => start,
            Align::End => end,
            Align::Center => (a.lo + a.hi) / 2.0 - pad_start - port / 2.0,
        };
        let (pos, dist) = if a.hi - a.lo > port + 0.01 {
            // An area covering the snapport: every offset that keeps it
            // covered is a snap position.
            let (lo, hi) = (start.min(end).clamp(0.0, max), start.max(end).clamp(0.0, max));
            if desired >= lo && desired <= hi { (desired, 0.0) } else { let p = pos.clamp(0.0, max); (p, (p - desired).abs()) }
        } else {
            let p = pos.clamp(0.0, max);
            (p, (p - desired).abs())
        };
        cands.push((pos, dist, a.stop));
    }
    let dir = from.map_or(0.0, |f| if (desired - f).abs() > 0.01 { (desired - f).signum() } else { 0.0 });
    let ahead = |c: &(f32, f32, bool)| (c.0 - from.unwrap_or(0.0)) * dir >= -0.01;
    let pool: Vec<(f32, f32, bool)> = if dir != 0.0 && cands.iter().any(ahead) { cands.iter().copied().filter(ahead).collect() } else { cands.clone() };
    let mut best: Option<(f32, f32)> = None;
    for &(pos, dist, _) in &pool {
        if best.is_none_or(|(_, d)| dist < d - 0.001) {
            best = Some((pos, dist));
        }
    }
    if let (Some((pos, dist)), Some(f)) = (best, from) {
        if dir != 0.0 {
            // The closest `always` area between the start and the target.
            let stop = cands
                .iter()
                .filter(|c| c.2 && (c.0 - f) * dir > 0.01 && (pos - c.0) * dir > 0.01)
                .min_by(|p, q| (p.0 - f).abs().total_cmp(&(q.0 - f).abs()));
            if let Some(c) = stop {
                best = Some((c.0, dist));
            }
        }
    }
    match best {
        Some((pos, dist)) if mandatory || dist <= port * PROXIMITY => pos,
        _ => desired,
    }
}

impl crate::Engine {
    /// Where a script scroll of `node` (`None`: the viewport) to `to`
    /// lands once snapped.
    /// `from` is the offset of a relative scroll (`scrollBy`).
    pub(crate) fn snap_position(&self, page: &Page, node: Option<NodeId>, to: (f32, f32), from: Option<(f32, f32)>) -> (f32, f32) {
        self.snap_compute(page, node, to, from).map_or(to, |(_, pos)| pos)
    }

    /// Re-snap the mandatory snap containers whose snap positions changed
    /// since the last layout checked (a resize, content added): their
    /// offset moves to the closest new snap position. Scrolling alone does
    /// not change snap positions, so a user scroll is never pulled back.
    pub(crate) fn resnap_after_layout(&self, page: &mut Page) {
        // Moving a container lays out again, which comes back here.
        if page.snapping {
            return;
        }
        page.snapping = true;
        self.resnap_containers(page);
        page.snapping = false;
        page.snap_layouts = page.incr.stats.layout_full + page.incr.stats.layout_incremental;
    }

    fn resnap_containers(&self, page: &mut Page) {
        let layouts = page.incr.stats.layout_full + page.incr.stats.layout_incremental;
        if page.snap_layouts == layouts {
            return;
        }
        page.snap_layouts = layouts;
        let mut containers: Vec<Option<NodeId>> = Vec::new();
        if page.doc.html_element().and_then(|h| page.styles.get(h)).and_then(|s| snap_type(s)).is_some_and(|t| t.2) {
            containers.push(None);
        }
        collect_containers(&page.layout.root, &mut containers);
        let mut seen: Vec<(Option<NodeId>, u64)> = Vec::new();
        for c in containers {
            let cur = match c {
                None => page.page_scroll,
                Some(n) => match self.element_scroll(page, n) {
                    Some((o, _)) => o,
                    None => continue,
                },
            };
            let Some((sig, pos)) = self.snap_compute(page, c, cur, None) else { continue };
            let known = page.snap_sigs.iter().find(|(k, _)| *k == c).map(|(_, v)| *v);
            seen.push((c, sig));
            if known == Some(sig) || pos == cur {
                continue;
            }
            match c {
                None => {
                    page.page_scroll = pos;
                    page.requested_scroll = Some(pos);
                    page.scroll_anchored = true;
                    page.script.scroll_event_pending = true;
                    page.incr.dl_dirty = true;
                }
                Some(n) => self.apply_scroll_offset(page, n, pos),
            }
        }
        page.snap_sigs = seen;
    }

    /// The signature of a container's snap positions and where `to` lands.
    fn snap_compute(&self, page: &Page, node: Option<NodeId>, to: (f32, f32), from: Option<(f32, f32)>) -> Option<(u64, (f32, f32))> {
        let html = page.doc.html_element()?;
        let (style, port, origin, offset, max, scan_root) = match node {
            None => {
                let vp = page.viewport;
                let st = page.styles.get(html)?.clone();
                let max = ((page.content_width() - vp.width).max(0.0), (page.content_height() - vp.height).max(0.0));
                (st, (vp.width, vp.height), (0.0, 0.0), (0.0, 0.0), max, rabbithole_dom::Document::ROOT)
            }
            Some(n) => {
                let (b, r) = page.layout.box_in_document(&page.doc, n)?;
                if !b.scroll_container {
                    return None;
                }
                // Areas fragmented into columns are not placed on the scrolling axis yet.
                if b.style.column_count.is_some() || b.style.column_width.is_some() {
                    return None;
                }
                let p = b.padding_rect();
                let area = scrolling_area(b);
                let max = ((b.scroll_width.max(area.0) - p.w).max(0.0), (b.scroll_height.max(area.1) - p.h).max(0.0));
                let bw = &b.style.border_width;
                (b.style.clone(), (p.w, p.h), (r.x + bw.left, r.y + bw.top), b.scroll_offset, max, n)
            }
        };
        let (snap_x, snap_y, mandatory) = snap_type(&style)?;
        let edges = style.rare.as_ref().and_then(|r| r.scroll()).cloned().unwrap_or_default();
        let pad = |i: usize, base: f32| edges.padding[i].resolve(base).unwrap_or(0.0);
        // Percentages of scroll-padding are of the scrollport.
        let (pt, pr, pb, pl) = (pad(0, port.1), pad(1, port.0), pad(2, port.1), pad(3, port.0));
        let (port_w, port_h) = ((port.0 - pl - pr).max(0.0), (port.1 - pt - pb).max(0.0));
        let vertical = style.writing_mode.is_vertical();
        let rtl = style.direction == Direction::Rtl;
        let shift = (offset.0 - origin.0, offset.1 - origin.1);

        let mut areas: Vec<(AreaAxis, AreaAxis)> = Vec::new();
        for d in page.doc.descendants(scan_root) {
            if d == html {
                continue;
            }
            let Some(st) = page.styles.get(d) else { continue };
            if st.position == Position::Fixed {
                continue;
            }
            let stop = keyword_props::computed(st, "scroll-snap-stop").is_some_and(|v| v == "always");
            let (ax, ay) = snap_align(st, vertical, rtl);
            if ax == Align::None && ay == Align::None {
                continue;
            }
            if nearest_container(page, html, d) != node {
                continue;
            }
            let Some(r) = page.layout_rect_of(d) else { continue };
            let m = st.rare.as_ref().and_then(|r| r.scroll()).map(|e| e.margin).unwrap_or([0.0; 4]);
            let (x, y) = (r.x + shift.0, r.y + shift.1);
            areas.push((AreaAxis { lo: x - m[3], hi: x + r.w + m[1], align: ax, stop }, AreaAxis { lo: y - m[0], hi: y + r.h + m[2], align: ay, stop }));
        }
        let dx = to.0.clamp(0.0, max.0);
        let dy = to.1.clamp(0.0, max.1);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for v in [port_w, port_h, pl, pt, max.0, max.1] {
            v.to_bits().hash(&mut hasher);
        }
        for (ax, ay) in &areas {
            for a in [ax, ay] {
                (a.lo.to_bits(), a.hi.to_bits(), a.align as u8).hash(&mut hasher);
            }
        }
        let sig = hasher.finish();
        // The areas of one axis; with a position on the other axis, only the
        // areas visible in the snapport there.
        let overlaps = |a: &AreaAxis, pos: f32, pad: f32, port: f32| a.hi > pos + pad && a.lo < pos + pad + port;
        let axis_list = |on_x: bool, cross: Option<f32>| -> Vec<AreaAxis> {
            let all = || areas.iter().map(|(ax, ay)| if on_x { *ax } else { *ay }).collect::<Vec<_>>();
            let Some(p) = cross else { return all() };
            let seen: Vec<AreaAxis> = areas
                .iter()
                .filter(|(ax, ay)| if on_x { overlaps(ay, p, pt, port_h) } else { overlaps(ax, p, pl, port_w) })
                .map(|(ax, ay)| if on_x { *ax } else { *ay })
                .collect();
            if seen.iter().any(|a| a.align != Align::None) { seen } else { all() }
        };
        let (nx, ny) = if snap_x && snap_y {
            let x1 = snap_axis(dx, max.0, port_w, pl, &axis_list(true, None), mandatory, from.map(|f| f.0));
            let y1 = snap_axis(dy, max.1, port_h, pt, &axis_list(false, Some(x1)), mandatory, from.map(|f| f.1));
            let x2 = snap_axis(dx, max.0, port_w, pl, &axis_list(true, Some(y1)), mandatory, from.map(|f| f.0));
            (x2, y1)
        } else {
            (
                if snap_x { snap_axis(dx, max.0, port_w, pl, &axis_list(true, None), mandatory, from.map(|f| f.0)) } else { dx },
                if snap_y { snap_axis(dy, max.1, port_h, pt, &axis_list(false, None), mandatory, from.map(|f| f.1)) } else { dy },
            )
        };
        Some((sig, (nx, ny)))
    }
}

/// The scroll containers under `b` with a mandatory `scroll-snap-type`.
fn collect_containers(b: &rabbithole_layout::LayoutBox, out: &mut Vec<Option<NodeId>>) {
    if b.scroll_container && b.node.is_some() && snap_type(&b.style).is_some_and(|t| t.2) {
        out.push(b.node);
    }
    for c in &b.children {
        collect_containers(c, out);
    }
}

/// The scroll container whose scrolling area holds `d`'s box: the nearest
/// scrolling ancestor, skipping those an absolutely positioned box escapes.
/// `None` is the viewport.
fn nearest_container(page: &Page, html: NodeId, d: NodeId) -> Option<NodeId> {
    let mut escaping = page.styles.get(d).is_some_and(|s| s.position == Position::Absolute);
    let mut cur = page.doc.flat_parent(d);
    while let Some(a) = cur {
        if a == html {
            return None;
        }
        if let Some(st) = page.styles.get(a) {
            if escaping && st.position != Position::Static {
                escaping = false;
            }
            if !escaping && page.layout.box_of(&page.doc, a).is_some_and(|b| b.scroll_container) {
                return Some(a);
            }
        }
        cur = page.doc.flat_parent(a);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(lo: f32, hi: f32, align: Align) -> AreaAxis {
        AreaAxis { lo, hi, align, stop: false }
    }

    #[test]
    fn mandatory_snaps_to_the_closest_start() {
        let areas = [area(0.0, 600.0, Align::Start), area(1000.0, 1600.0, Align::Start)];
        assert_eq!(snap_axis(800.0, 3200.0, 800.0, 0.0, &areas, true, None), 1000.0);
        assert_eq!(snap_axis(300.0, 3200.0, 800.0, 0.0, &areas, true, None), 0.0);
    }

    #[test]
    fn proximity_only_snaps_when_close() {
        let areas = [area(1000.0, 1200.0, Align::Start)];
        assert_eq!(snap_axis(100.0, 3000.0, 600.0, 0.0, &areas, false, None), 100.0);
        assert_eq!(snap_axis(900.0, 3000.0, 600.0, 0.0, &areas, false, None), 1000.0);
    }

    #[test]
    fn padding_and_alignment_move_the_position() {
        let areas = [area(500.0, 700.0, Align::End), area(1000.0, 1200.0, Align::Center)];
        // End: 700 - pad(50) - port(400) = 250.
        assert_eq!(snap_axis(240.0, 2000.0, 400.0, 50.0, &areas[..1], true, None), 250.0);
        // Center: 1100 - 50 - 200 = 850.
        assert_eq!(snap_axis(900.0, 2000.0, 400.0, 50.0, &areas[1..], true, None), 850.0);
    }

    #[test]
    fn positions_clamp_to_the_scroll_range_and_covering_areas_do_not_pull() {
        let areas = [area(3000.0, 3200.0, Align::Start)];
        assert_eq!(snap_axis(0.0, 500.0, 400.0, 0.0, &areas, true, None), 500.0);
        let big = [area(0.0, 2000.0, Align::Start)];
        assert_eq!(snap_axis(700.0, 2000.0, 400.0, 0.0, &big, true, None), 700.0);
    }

    #[test]
    fn a_relative_scroll_does_not_pass_an_always_area() {
        let mut stop = area(100.0, 150.0, Align::Start);
        stop.stop = true;
        let areas = [area(0.0, 50.0, Align::Start), stop, area(200.0, 250.0, Align::Start)];
        assert_eq!(snap_axis(300.0, 2000.0, 400.0, 0.0, &areas, true, Some(0.0)), 100.0);
        // An absolute scroll takes the closest position whatever it passes.
        assert_eq!(snap_axis(300.0, 2000.0, 400.0, 0.0, &areas, true, None), 200.0);
    }
}
