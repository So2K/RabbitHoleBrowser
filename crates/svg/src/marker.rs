//! SVG markers. The vertices are the command endpoints, not the points
//! introduced by flattening a curve for the rasterizer.

use crate::style::Props;
use crate::units::{css_angle, length_or, parse_aspect_ratio, parse_number_list, parse_viewbox, transform_point, viewbox_transform, AspectRatio, ViewBox};
use rabbithole_gfx::{Matrix, PathSeg, Point, Rect};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;

/// An unset slot inherits. The empty string explicitly disables a marker.
pub type Refs = Arc<[Option<Arc<str>>; 3]>;

pub fn set(refs: &mut Option<Refs>, name: &str, value: &str) {
    let id = if value.eq_ignore_ascii_case("inherit") || value.eq_ignore_ascii_case("unset") {
        if refs.is_none() { return; }
        None
    } else if value.eq_ignore_ascii_case("initial") {
        Some(Arc::from(""))
    } else {
        let tokens = rabbithole_css::Tokenizer::tokenize(value);
        let Some(url) = rabbithole_style::cascade::svg_marker_value(&tokens) else { return };
        // This tree can resolve only same-document references.
        let id = url.and_then(|s| s.strip_prefix('#')).unwrap_or("");
        Some(Arc::from(crate::percent_decode(id).as_ref()))
    };
    let slots = Arc::make_mut(refs.get_or_insert_with(Default::default));
    match name {
        "marker-start" => slots[0] = id,
        "marker-mid" => slots[1] = id,
        "marker-end" => slots[2] = id,
        _ => slots.fill(id),
    }
    if slots.iter().all(Option::is_none) { *refs = None; }
}

pub fn inherit(parent: &mut Option<Refs>, specified: &Refs) {
    if let Some(base) = parent {
        if specified.iter().any(Option::is_none) {
            let slots = Arc::make_mut(base);
            for (slot, value) in slots.iter_mut().zip(specified.iter()) {
                if value.is_some() {
                    slot.clone_from(value);
                }
            }
            return;
        }
    }
    *parent = Some(specified.clone());
}

#[derive(Clone, Copy, Debug)]
enum Orientation {
    Fixed(f32),
    Auto,
    AutoStartReverse,
}

#[derive(Clone, Debug)]
pub struct Marker {
    pub viewbox: Option<ViewBox>,
    pub par: AspectRatio,
    pub viewport: Rect,
    pub props: Props,
    pub stroke_units: bool,
    pub clip: Option<Vec<PathSeg>>,
    /// Conservative reach from a vertex, before orient and markerUnits.
    pub radius: f32,
    orient: Orientation,
}

impl Marker {
    pub fn parse<'a>(attr: impl Fn(&str) -> Option<&'a str>, (vw, vh): (f32, f32)) -> Option<Self> {
        let width = length_or(attr("markerwidth"), vw, 3.0);
        let height = length_or(attr("markerheight"), vh, 3.0);
        if !(width > 0.0 && height > 0.0) { return None; }
        let vb = attr("viewbox");
        let viewbox = vb.and_then(parse_viewbox);
        if viewbox.is_none() && vb.map(parse_number_list).is_some_and(|v| v.len() == 4 && (v[2] == 0.0 || v[3] == 0.0)) {
            return None;
        }
        let par = parse_aspect_ratio(attr("preserveaspectratio"));
        let bounds = viewbox.unwrap_or(ViewBox { x: 0.0, y: 0.0, w: width, h: height });
        let x = match attr("refx") {
            Some("left") => bounds.x,
            Some("center") => bounds.x + bounds.w / 2.0,
            Some("right") => bounds.x + bounds.w,
            value => length_or(value, bounds.w, 0.0),
        };
        let y = match attr("refy") {
            Some("top") => bounds.y,
            Some("center") => bounds.y + bounds.h / 2.0,
            Some("bottom") => bounds.y + bounds.h,
            value => length_or(value, bounds.h, 0.0),
        };
        // Align the reference point *after* applying viewBox, including
        // any translation due to preserveAspectRatio.
        let m = viewbox_transform(bounds, Rect::new(0.0, 0.0, width, height), par);
        let anchor = transform_point(&m, Point { x, y });
        let viewport = Rect::new(-anchor.x, -anchor.y, width, height);
        let orient = match attr("orient").unwrap_or("").trim() {
            "auto" => Orientation::Auto,
            "auto-start-reverse" => Orientation::AutoStartReverse,
            angle => Orientation::Fixed(css_angle(angle).filter(|v| v.is_finite()).unwrap_or(0.0)),
        };
        let stroke_units = attr("markerunits") != Some("userSpaceOnUse");
        Some(Self { viewbox, par, viewport, orient, stroke_units, clip: None, radius: 0.0, props: Props::default() })
    }

    pub fn size(&self) -> (f32, f32) {
        self.viewbox.map_or((self.viewport.w, self.viewport.h), |v| (v.w, v.h))
    }

    pub fn placement(&self, start: bool, point: Point, angle: f32, unit: f32) -> Matrix {
        let degrees = match self.orient {
            Orientation::Fixed(a) => a.to_degrees(),
            Orientation::AutoStartReverse if start => angle.to_degrees() + 180.0,
            _ => angle.to_degrees(),
        }.rem_euclid(360.0);
        // Keep equivalent explicit and automatic orientations identical
        // across the rounding error of a degree/radian conversion.
        let nearest = degrees.round();
        let degrees = if (degrees - nearest).abs() <= degrees * f32::EPSILON { nearest } else { degrees };
        let (sin, cos) = degrees.to_radians().sin_cos();
        // Keep axis-aligned markers on the fast rectangular clip path.
        let scaled = |v: f32| if v.abs() < 1e-6 { 0.0 } else { v * unit };
        [scaled(cos), scaled(sin), -scaled(sin), scaled(cos), point.x, point.y]
    }
}

fn angle(a: Point, b: Point) -> Option<f32> {
    (a != b).then(|| (b.y - a.y).atan2(b.x - a.x))
}

fn bisect(incoming: Option<f32>, outgoing: Option<f32>) -> f32 {
    let (Some(a), Some(b)) = (incoming, outgoing) else { return incoming.or(outgoing).unwrap_or(0.0) };
    let d = b - a;
    if (d.abs() - PI).abs() < 1e-6 {
        // At an exact reversal use the outgoing direction plus 90 degrees.
        return b + FRAC_PI_2;
    }
    a + (if d > PI { d - TAU } else if d < -PI { d + TAU } else { d }) / 2.0
}

/// Endpoint and outgoing/incoming tangents. Ignore coincident control
/// points at either end of a Bézier, and preserve a single vertex per arc.
fn segment(from: Point, start: Point, seg: &PathSeg) -> (Point, Option<(f32, f32)>) {
    let line = |p| (p, angle(from, p).map(|a| (a, a)));
    let curve = |c1, c2, p| {
        let first = angle(from, c1).or_else(|| angle(from, c2)).or_else(|| angle(from, p));
        let last = angle(c2, p).or_else(|| angle(c1, p)).or_else(|| angle(from, p));
        (p, first.zip(last))
    };
    match *seg {
        PathSeg::LineTo(p) => line(p),
        PathSeg::QuadTo(c, p) => curve(c, c, p),
        PathSeg::CubicTo(c1, c2, p) => curve(c1, c2, p),
        PathSeg::ArcTo { rx, ry, rotation, large_arc, sweep, to } => {
            let curves = rabbithole_gfx::path::arc_to_cubics(from, rx, ry, rotation, large_arc, sweep, to);
            match (curves.first(), curves.last()) {
                (Some(first), Some(last)) => curve(first.0, last.1, to),
                _ => line(to),
            }
        }
        PathSeg::Close => line(start),
        PathSeg::MoveTo(p) => (p, None),
    }
}

/// Walk each subpath without materializing another vertex list. Only
/// the first and last vertices of the whole path use start/end markers.
pub fn positions(path: &[PathSeg], mut visit: impl FnMut(usize, Point, f32) -> bool) {
    let mut path = path;
    let mut start = Point { x: 0.0, y: 0.0 };
    let mut first = true;
    while !path.is_empty() {
        if let PathSeg::MoveTo(p) = path[0] {
            start = p;
            path = &path[1..];
        }
        // A command following a close starts a new implicit subpath.
        let count = path.iter().position(|s| matches!(s, PathSeg::MoveTo(_) | PathSeg::Close)).unwrap_or(path.len());
        let closed = matches!(path.get(count), Some(PathSeg::Close));
        let (segments, rest) = path.split_at(count + usize::from(closed));
        path = rest;
        if segments.is_empty() { continue; }

        let mut incoming = None;
        if closed {
            // The join at the start of a closed path needs the final
            // incoming direction, even when the last segment has no length.
            let mut p = start;
            for seg in segments {
                let (to, dirs) = segment(p, start, seg);
                if let Some((_, end)) = dirs { incoming = Some(end); }
                p = to;
            }
        }
        let mut p = start;
        let mut initial = None;
        let mut pending = 0;
        for seg in segments {
            let (to, dirs) = segment(p, start, seg);
            // Closing a curve that already ends at its start joins the
            // endpoint, without inserting a second coincident mid marker.
            if segments.len() > 1 && matches!(seg, PathSeg::Close) && dirs.is_none() { continue; }
            pending += 1;
            if let Some((outgoing, end)) = dirs {
                initial.get_or_insert(outgoing);
                let angle = bisect(incoming, Some(outgoing));
                // Runs of zero-length segments share their neighbours'
                // directions, but each endpoint remains a marker vertex.
                for _ in 0..pending {
                    if !visit(usize::from(!first), p, angle) { return; }
                    first = false;
                }
                pending = 0;
                incoming = Some(end);
            }
            p = to;
        }
        let angle = bisect(incoming, if closed { initial } else { None });
        for i in 0..=pending {
            let index = if first { 0 } else if i == pending && path.is_empty() { 2 } else { 1 };
            if !visit(index, p, angle) { return; }
            first = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rabbithole_gfx::parse_svg_path;

    #[test]
    fn positions_keep_real_vertices_and_bound_traversal() {
        let path = parse_svg_path("M10 10C10 10 20 10 20 10 A10 10 0 0 1 10 20Q10 10 10 10Z");
        let mut actual = Vec::new();
        positions(&path, |kind, point, angle| {
            assert!(angle.is_finite());
            actual.push((kind, point.x, point.y));
            true
        });
        assert_eq!(actual, [(0, 10.0, 10.0), (1, 20.0, 10.0), (1, 10.0, 20.0), (2, 10.0, 10.0)]);
        let path = parse_svg_path("M1 1L1 1L1 1L1 10L1 20");
        let mut count = 0;
        positions(&path, |_, _, angle| {
            assert_eq!(angle, FRAC_PI_2);
            count += 1;
            count < 2
        });
        assert_eq!(count, 2);
    }
}
