//! Distance along a text path in local user coordinates. Geometry is
//! resolved after building the whole tree, including forward references
//! and CSS transforms. A text path needs no per-character stored state.

use crate::parse::{attr_ci, Built, Kind};
use crate::text::TextNode;
use crate::units::{invert, multiply, parse_length, transform_point, transform_rect_bounds, Length};
use rabbithole_dom::{Document, NodeId};
use rabbithole_gfx::path::{arc_to_cubics_within, visit_svg_path};
use rabbithole_gfx::{Matrix, PathSeg, Point, Rect, IDENTITY};
use std::collections::HashMap;
use std::sync::Arc;

/// Limit the combined source commands and flattened edges of all guides
/// in a drawing. A referenced shape contributes only once.
const MAX_PARTS: usize = 1 << 16;

#[derive(Clone, Debug)]
pub(crate) struct TextPath {
    pub start: usize,
    pub end: usize,
    owner: NodeId,
    guide: Option<Arc<Guide>>,
    offset: f32,
    reverse: bool,
    // Text shaping takes place before the text's writing-mode rotation.
    local: Option<Matrix>,
}

#[derive(Debug)]
struct Guide {
    edges: Box<[Edge]>,
    length: f64,
    first: Point,
    last: Point,
    bounds: Rect,
}

/// Maximum distance between a guide curve and its polyline. It is much
/// finer than the paint tolerance: a cell is rigid, so a shifted chord
/// would move the whole glyph and make equal geometry place differently
/// depending on how a curve happened to be subdivided.
const CURVE_TOLERANCE: f32 = 0.002;

/// Largest angle of one cubic standing in for an arc of the guide. Lengths
/// along the guide, in particular from its far end for side=right, must
/// not depend on how coarsely arcs are approximated.
const ARC_PIECE: f32 = std::f32::consts::FRAC_PI_8;

/// Upper bound on the samples of one cubic, whatever its size.
const MAX_CURVE_SAMPLES: usize = 2048;

#[derive(Debug)]
struct Edge {
    from: Point,
    /// Unit vector of the chord, used for the position.
    chord: Point,
    /// Unit tangents at both ends. A sampled curve interpolates between
    /// them, so the rotation follows the curve rather than its chords.
    start: Point,
    end: Point,
    len: f64,
    at: f64,
}

impl Edge {
    fn tangent(&self, along: f64) -> Point {
        if self.len <= 0.0 { return self.start; }
        let t = (along / self.len).clamp(0.0, 1.0) as f32;
        let x = self.start.x + (self.end.x - self.start.x) * t;
        let y = self.start.y + (self.end.y - self.start.y) * t;
        let norm = x.hypot(y);
        if norm > 1e-6 { Point::new(x / norm, y / norm) } else { self.start }
    }
}

/// Radii and sweep of the axis-aligned quarter ellipse that `cubic` is the
/// usual four-thirds-tan approximation of, if it is one.
fn quarter_ellipse(cubic: [Point; 4]) -> Option<(f32, f32, bool)> {
    const K: f32 = 0.552_284_8;
    let [p0, p1, p2, p3] = cubic;
    let (dx, dy) = (p3.x - p0.x, p3.y - p0.y);
    let eps = 1e-4 * dx.abs().max(dy.abs());
    if !(dx.abs() > 1e-3 && dy.abs() > 1e-3) || !eps.is_finite() { return None; }
    let near = |a: f32, b: f32| (a - b).abs() <= eps;
    // The tangent leaves along y and arrives along x, or the reverse.
    if near(p1.x, p0.x) && near(p1.y, p0.y + K * dy) && near(p2.x, p3.x - K * dx) && near(p2.y, p3.y) {
        return Some((dx.abs(), dy.abs(), dx * dy < 0.0));
    }
    if near(p1.y, p0.y) && near(p1.x, p0.x + K * dx) && near(p2.y, p3.y - K * dy) && near(p2.x, p3.x) {
        return Some((dx.abs(), dy.abs(), dx * dy > 0.0));
    }
    None
}

fn unit(a: Point, b: Point) -> Option<Point> {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let len = dx.hypot(dy);
    (len.is_finite() && len > 0.0).then(|| Point::new(dx / len, dy / len))
}

/// Samples of a cubic that follow its curve to `CURVE_TOLERANCE`, with the
/// exact tangents of both ends.
fn sample_cubic(p: [Point; 4]) -> (Vec<Point>, Option<Point>, Option<Point>) {
    let [p0, p1, p2, p3] = p;
    let dd1 = (p0.x - 2.0 * p1.x + p2.x).hypot(p0.y - 2.0 * p1.y + p2.y);
    let dd2 = (p1.x - 2.0 * p2.x + p3.x).hypot(p1.y - 2.0 * p2.y + p3.y);
    let dd = dd1.max(dd2);
    let n = if dd.is_finite() {
        ((dd * 0.75 / CURVE_TOLERANCE).sqrt().ceil() as usize).clamp(1, MAX_CURVE_SAMPLES)
    } else { 1 };
    let mut points = Vec::with_capacity(n + 1);
    points.push(p0);
    for i in 1..=n {
        let t = i as f32 / n as f32;
        let m = 1.0 - t;
        let (a, b, c, d) = (m * m * m, 3.0 * m * m * t, 3.0 * m * t * t, t * t * t);
        points.push(if i == n { p3 } else {
            Point::new(a * p0.x + b * p1.x + c * p2.x + d * p3.x, a * p0.y + b * p1.y + c * p2.y + d * p3.y)
        });
    }
    let first = unit(p0, p1).or_else(|| unit(p0, p2)).or_else(|| unit(p0, p3));
    let last = unit(p2, p3).or_else(|| unit(p1, p3)).or_else(|| unit(p0, p3));
    (points, first, last)
}

impl Guide {
    fn build(path: &[PathSeg], matrix: Matrix, remaining: &mut usize) -> Option<Arc<Self>> {
        let PathSeg::MoveTo(start) = *path.first()? else { return None };
        *remaining = remaining.checked_sub(path.len())?;
        let first = transform_point(&matrix, start);
        if !first.x.is_finite() || !first.y.is_finite() { return None; }
        let mut edges = Vec::new();
        let mut length = 0.0;
        let (mut x0, mut x1, mut y0, mut y1) = (first.x, first.x, first.y, first.y);
        let mut last = first;
        let mut line = |p: Point, draw: bool, dirs: Option<(Point, Point)>| -> Option<()> {
            let dx = p.x - last.x;
            let dy = p.y - last.y;
            let len = dx.hypot(dy);
            if !len.is_finite() { return None; }
            if draw && len > 0.0 {
                *remaining = remaining.checked_sub(1)?;
                let chord = Point::new(dx / len, dy / len);
                let (start, end) = dirs.unwrap_or((chord, chord));
                edges.push(Edge { from: last, chord, start, end, len: len as f64, at: length });
                length += len as f64;
            }
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
            last = p;
            Some(())
        };
        // Sample one curve at a time so an enormous guide cannot produce
        // an unbounded temporary point buffer. Interior vertices share the
        // mean direction of their two chords; the ends keep the curve's own
        // tangent, so a corner between two segments stays a corner.
        let curve = |cubic: [Point; 4], line: &mut dyn FnMut(Point, bool, Option<(Point, Point)>) -> Option<()>| -> Option<()> {
            let (mut pts, first, last) = sample_cubic(cubic.map(|p| transform_point(&matrix, p)));
            pts.dedup_by(|b, a| a.x == b.x && a.y == b.y);
            let chords: Vec<Point> = pts.windows(2).filter_map(|w| unit(w[0], w[1])).collect();
            for (i, w) in pts.windows(2).enumerate() {
                let Some(&chord) = chords.get(i) else { break };
                let at_start = if i == 0 { first.unwrap_or(chord) } else {
                    let (a, b) = (chords[i - 1], chord);
                    unit(Point::new(0.0, 0.0), Point::new(a.x + b.x, a.y + b.y)).unwrap_or(chord)
                };
                let at_end = if i + 1 == chords.len() { last.unwrap_or(chord) } else {
                    let (a, b) = (chord, chords[i + 1]);
                    unit(Point::new(0.0, 0.0), Point::new(a.x + b.x, a.y + b.y)).unwrap_or(chord)
                };
                line(w[1], true, Some((at_start, at_end)))?;
            }
            Some(())
        };
        let mut cursor = start;
        let mut origin = start;
        for seg in &path[1..] {
            cursor = match *seg {
                PathSeg::MoveTo(p) => {
                    origin = p;
                    line(transform_point(&matrix, p), false, None)?;
                    p
                }
                PathSeg::LineTo(p) => { line(transform_point(&matrix, p), true, None)?; p }
                PathSeg::Close => { line(transform_point(&matrix, origin), true, None)?; origin }
                PathSeg::QuadTo(c, p) => {
                    let third = |a: Point, b: Point| Point::new(a.x + (b.x - a.x) * (2.0 / 3.0), a.y + (b.y - a.y) * (2.0 / 3.0));
                    curve([cursor, third(cursor, c), third(p, c), p], &mut line)?;
                    p
                }
                PathSeg::CubicTo(c1, c2, p) => {
                    if let Some((rx, ry, sweep)) = quarter_ellipse([cursor, c1, c2, p]) {
                        // The stock approximation of a quarter ellipse, as
                        // written for circles, ellipses and rounded corners.
                        // Follow the ellipse it stands for, so that these
                        // shapes measure like the same figure drawn with arcs.
                        let mut from = cursor;
                        for (c1, c2, to) in arc_to_cubics_within(cursor, rx, ry, 0.0, false, sweep, p, ARC_PIECE) {
                            curve([from, c1, c2, to], &mut line)?;
                            from = to;
                        }
                    } else {
                        curve([cursor, c1, c2, p], &mut line)?;
                    }
                    p
                }
                PathSeg::ArcTo { rx, ry, rotation, large_arc, sweep, to } => {
                    let mut from = cursor;
                    for (c1, c2, p) in arc_to_cubics_within(cursor, rx, ry, rotation, large_arc, sweep, to, ARC_PIECE) {
                        curve([from, c1, c2, p], &mut line)?;
                        from = p;
                    }
                    to
                }
            };
        }
        let bounds = Rect::new(x0, y0, x1 - x0, y1 - y0);
        if !bounds.w.is_finite() || !bounds.h.is_finite() || !(length as f32).is_finite() { return None; }
        Some(Arc::new(Self { edges: edges.into_boxed_slice(), length, first, last, bounds }))
    }
}

impl TextPath {
    pub fn new(start: usize, end: usize, owner: NodeId) -> Self {
        Self { start, end, owner, guide: None, offset: 0.0, reverse: false, local: None }
    }

    fn resolve(&mut self, doc: &Document, tree: &Built, cache: &mut HashMap<usize, Option<Arc<Guide>>>,
        remaining: &mut usize)
    {
        let attr = |name| attr_ci(doc, self.owner, name);
        self.reverse = attr("side").map(str::trim) == Some("right");
        let mut declared = None;
        // A syntactically valid prefix wins over href, including a single
        // move. Empty or wholly invalid path data falls back to href.
        let mut inline = Vec::new();
        if let Some(data) = attr("path") {
            let _ = visit_svg_path(data, |cmd| {
                if inline.len() <= *remaining { inline.push(cmd.segment); }
            });
        }
        let guide = if !inline.is_empty() {
            Guide::build(&inline, IDENTITY, remaining)
        } else {
            let Some(id) = attr("href").or_else(|| attr("xlink:href")).and_then(|v| v.trim().strip_prefix('#')) else { return };
            let Some(&index) = tree.ids.get(crate::percent_decode(id).as_ref()) else { return };
            let target = &tree.nodes[index];
            let Kind::Shape { path, .. } = &target.kind else { return };
            declared = target.spec.path_length;
            cache.entry(index).or_insert_with(|| Guide::build(path, target.transform, remaining)).clone()
        };
        let Some(guide) = guide else { return };
        let length = guide.length as f32;
        self.offset = match attr("startOffset").and_then(parse_length) {
            Some(Length::Px(v)) if v != 0.0 => declared.map_or(v, |n| length * (v / n)),
            Some(l) => l.resolve(length),
            None => 0.0,
        };
        self.guide = Some(guide);
    }

    fn end_point(&self) -> Option<Point> {
        let guide = self.guide.as_ref()?;
        let point = if self.reverse { guide.first } else { guide.last };
        Some(self.local.map_or(point, |m| transform_point(&m, point)))
    }

    /// The cell is rigid. Place its midpoint on the guide, rotate it
    /// into the tangent and keep its baseline displacement on the normal.
    pub fn matrix(&self, midpoint: f32) -> Option<Matrix> {
        let guide = self.guide.as_ref()?;
        let mut d = (midpoint + self.offset) as f64;
        if !(0.0..=guide.length).contains(&d) { return None; }
        if self.reverse { d = guide.length - d; }
        let i = guide.edges.partition_point(|edge| edge.at <= d).checked_sub(1)?;
        let edge = &guide.edges[i];
        let along = (d - edge.at) as f32;
        let Point { x, y } = edge.chord;
        let Point { x: tx, y: ty } = edge.tangent(along as f64);
        let (u, v) = if self.reverse { (-tx, -ty) } else { (tx, ty) };
        let m = [u, v, -v, u, edge.from.x + x * along - u * midpoint,
            edge.from.y + y * along - v * midpoint];
        if !m[4].is_finite() || !m[5].is_finite() { return None; }
        Some(self.local.map_or(m, |local| multiply(&local, &m)))
    }

    /// An entire straight run fits on one horizontal edge. Preserve
    /// regular text rasterization and avoid a transform per cluster.
    pub fn translation(&self, start: f32, end: f32) -> Option<Matrix> {
        let guide = self.guide.as_ref()?;
        if guide.edges.len() != 1 || start > end || start + self.offset < 0.0 ||
            (end + self.offset) as f64 > guide.length { return None; }
        let m = self.matrix(start)?;
        (m[0] == 1.0 && m[1] == 0.0).then_some(m)
    }

    pub fn bounds(&self, pad: f32) -> Option<Rect> {
        let guide = self.guide.as_ref()?;
        if guide.edges.is_empty() { return None; }
        let rect = guide.bounds.inset(-pad, -pad, -pad, -pad);
        Some(self.local.map_or(rect, |m| transform_rect_bounds(&m, rect)))
    }
}

impl TextNode {
    pub(crate) fn path(&self, chunk: usize) -> Option<&TextPath> {
        let i = self.paths.partition_point(|p| p.end <= chunk);
        self.paths.get(i).filter(|p| p.start <= chunk)
    }
}

impl Built {
    pub(crate) fn resolve_text_paths(&mut self, doc: &Document, indices: &[usize]) {
        let mut cache = HashMap::new();
        let mut remaining = MAX_PARTS;
        for &i in indices {
            let Kind::Text(text) = &mut self.nodes[i].kind else { continue };
            let local = text.rotation().and_then(|m| invert(&m));
            let mut paths = std::mem::take(&mut text.paths);
            for p in &mut paths {
                p.local = local;
                p.resolve(doc, self, &mut cache, &mut remaining);
            }
            let Kind::Text(text) = &mut self.nodes[i].kind else { unreachable!() };
            for (j, p) in paths.iter().enumerate() {
                // A new path starts its own anchor. Absolute y doesn't
                // apply on a path, while dy still shifts the baseline.
                let first = &mut text.chunks[p.start];
                first.x.get_or_insert(0.0);
                first.y = Some(0.0);
                for c in &mut text.chunks[p.start + 1..p.end] { c.y = None; }
                if paths.get(j + 1).is_some_and(|next| next.start == p.end) { continue; }
                if let Some(after) = text.chunks.get_mut(p.end) {
                    let end = p.end_point().unwrap_or_default();
                    after.x.get_or_insert(end.x);
                    after.y.get_or_insert(end.y);
                }
            }
            text.paths = paths;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_paths_reuse_guide_edges_for_the_same_local_target() {
        let tree = crate::SvgTree::parse(r##"<svg>
            <text><textPath href="#a" startOffset="25%">A</textPath></text>
            <text><textPath href="#%61" side="right">B</textPath></text>
            <defs><path id="a" d="M10 15h100" transform="translate(5 10)"/></defs>
        </svg>"##).unwrap();
        let paths: Vec<_> = tree.built.nodes.iter().filter_map(|n| match &n.kind {
            Kind::Text(t) => t.paths.first(),
            _ => None,
        }).collect();
        assert_eq!(paths.len(), 2);
        assert!(Arc::ptr_eq(paths[0].guide.as_ref().unwrap(), paths[1].guide.as_ref().unwrap()));
        assert_eq!(paths[0].matrix(0.0), Some([1.0, 0.0, 0.0, 1.0, 40.0, 25.0]));
        assert_eq!(paths[1].matrix(0.0), Some([-1.0, 0.0, 0.0, -1.0, 115.0, 25.0]));
    }

    #[test]
    fn text_path_budget_counts_curve_edges_and_never_uses_a_truncated_guide() {
        let curve = [PathSeg::MoveTo(Point::new(0.0, 0.0)),
            PathSeg::QuadTo(Point::new(50.0, 100.0), Point::new(100.0, 0.0))];
        let mut budget = 5;
        assert!(Guide::build(&curve, IDENTITY, &mut budget).is_none());
        assert_eq!(budget, 0);
        let mut budget = MAX_PARTS;
        let guide = Guide::build(&curve, IDENTITY, &mut budget).unwrap();
        assert!(guide.edges.len() > 3);
        assert_eq!(budget + guide.edges.len() + curve.len(), MAX_PARTS);
    }

    fn circle_paths(a: &str, b: &str) -> Vec<TextPath> {
        let tree = crate::SvgTree::parse(&format!(r##"<svg>
            <defs><path id="cw" d="M 230,100 A 80,80 0 0,1 70,100 A 80,80 0 0,1 230,100"/>
            <path id="ccw" d="M 230,100 A 80,80 0 0,0 70,100 A 80,80 0 0,0 230,100"/></defs>
            <text><textPath href="#{a}" side="left">ABCD</textPath></text>
            <text><textPath href="#{b}" side="right">ABCD</textPath></text>
        </svg>"##)).unwrap();
        tree.built.nodes.iter().filter_map(|n| match &n.kind {
            Kind::Text(t) => t.paths.first().cloned(),
            _ => None,
        }).collect()
    }

    #[test]
    fn text_on_a_curve_follows_its_tangent_and_ignores_subdivision() {
        let paths = circle_paths("cw", "cw");
        // Cell midpoints of 16px text, on a circle of radius 80 around
        // (150, 100). The glyph cell origin is the point at the arc length
        // minus the cell midpoint along the tangent.
        for mid in [8.0f32, 24.0, 40.0, 56.0] {
            let m = paths[0].matrix(mid).unwrap();
            let angle = mid as f64 / 80.0;
            let (sin, cos) = angle.sin_cos();
            // The path is clockwise on screen from 3 o'clock.
            let (tx, ty) = (-sin, cos);
            assert!((m[0] as f64 - tx).abs() < 1e-4 && (m[1] as f64 - ty).abs() < 1e-4,
                "tangent at {mid}: {:?}", m);
            let px = m[4] as f64 + tx * mid as f64;
            let py = m[5] as f64 + ty * mid as f64;
            assert!((px - (150.0 + 80.0 * cos)).abs() < 5e-3 && (py - (100.0 + 80.0 * sin)).abs() < 5e-3,
                "position at {mid}: ({px}, {py})");
        }
    }

    #[test]
    fn side_right_on_a_curve_matches_the_reversed_path() {
        // A clockwise circle with side="right" is the counterclockwise
        // circle from the same start point.
        let right = circle_paths("ccw", "cw");
        for mid in [8.0f32, 24.0, 40.0, 56.0] {
            let want = right[0].matrix(mid).unwrap();
            let got = right[1].matrix(mid).unwrap();
            for (g, w) in got.iter().zip(want.iter()) {
                assert!((g - w).abs() < 1e-3, "at {mid}: {got:?} vs {want:?}");
            }
        }
    }

    #[test]
    fn circle_and_rounded_corners_measure_like_the_same_arcs() {
        let tree = crate::SvgTree::parse(r##"<svg>
            <defs><circle id="c" cx="340" cy="200" r="50"/>
            <path id="p" d="m 390,200 a 50,50 0 0 1 -100,0 50,50 0 0 1 100,0 z"/></defs>
            <text><textPath href="#c">Lorem ipsum dolor sit amet</textPath></text>
            <text><textPath href="#p">Lorem ipsum dolor sit amet</textPath></text>
        </svg>"##).unwrap();
        let paths: Vec<_> = tree.built.nodes.iter().filter_map(|n| match &n.kind {
            Kind::Text(t) => t.paths.first(),
            _ => None,
        }).collect();
        for mid in [8.0f32, 100.0, 250.0, 310.0] {
            let (a, b) = (paths[0].matrix(mid).unwrap(), paths[1].matrix(mid).unwrap());
            for (x, y) in a.iter().zip(b.iter()) {
                assert!((x - y).abs() < 1e-3, "at {mid}: {a:?} vs {b:?}");
            }
        }
    }
}
