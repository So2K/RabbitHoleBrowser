//! Distance along a text path in local user coordinates. Geometry is
//! resolved after building the whole tree, including forward references
//! and CSS transforms. A text path needs no per-character stored state.

use crate::parse::{attr_ci, Built, Kind};
use crate::text::TextNode;
use crate::units::{invert, multiply, parse_length, transform_point, transform_rect_bounds, Length};
use rabbithole_dom::{Document, NodeId};
use rabbithole_gfx::path::{flatten, visit_svg_path};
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

#[derive(Debug)]
struct Edge {
    from: Point,
    direction: Point,
    at: f64,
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
        let mut line = |p: Point, draw: bool| -> Option<()> {
            let dx = p.x - last.x;
            let dy = p.y - last.y;
            let len = dx.hypot(dy);
            if !len.is_finite() { return None; }
            if draw && len > 0.0 {
                *remaining = remaining.checked_sub(1)?;
                edges.push(Edge { from: last, direction: Point::new(dx / len, dy / len), at: length });
                length += len as f64;
            }
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            y0 = y0.min(p.y);
            y1 = y1.max(p.y);
            last = p;
            Some(())
        };
        let mut cursor = start;
        let mut origin = start;
        for seg in &path[1..] {
            cursor = match *seg {
                PathSeg::MoveTo(p) => {
                    origin = p;
                    line(transform_point(&matrix, p), false)?;
                    p
                }
                PathSeg::LineTo(p) => { line(transform_point(&matrix, p), true)?; p }
                PathSeg::Close => { line(transform_point(&matrix, origin), true)?; origin }
                PathSeg::QuadTo(_, p) | PathSeg::CubicTo(_, _, p) | PathSeg::ArcTo { to: p, .. } => {
                    // Flatten one curve at a time so an enormous guide
                    // cannot produce an unbounded temporary point buffer.
                    let poly = flatten(&[PathSeg::MoveTo(cursor), seg.clone()], &matrix, 0.02);
                    for c in poly.contours {
                        for point in c.points.into_iter().skip(1) { line(point, true)?; }
                    }
                    p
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
        let Point { x, y } = edge.direction;
        let (u, v) = if self.reverse { (-x, -y) } else { (x, y) };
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
}
