//! Text content queries use the placed runs used for SVG painting and
//! hit testing. Coordinates here are local, before the screen transform.

use crate::paint::{layout_text, TextRun};
use crate::parse::Kind;
use crate::style::Props;
use crate::units::transform_point;
use rabbithole_dom::{Document, NodeId};
use rabbithole_gfx::font::SvgTextMetrics;
use rabbithole_gfx::{FontContext, Point, Rect};
use std::ops::Range;

impl crate::SvgTree {
    /// Measure addressable UTF-16 positions in `node`, relative to the
    /// start of that element even when it is a nested tspan.
    pub fn measure_text(&self, fonts: &FontContext, doc: &Document, node: NodeId,
        range: Range<usize>, point: Option<Point>) -> Option<SvgTextMetrics>
    {
        let owner = doc.ancestor_or_self(node, |id| doc.is_element(id, "text"))?;
        // Nodes are stored children first. Follow only the original DOM
        // ancestors, never a <use> that references the text.
        let mut next = owner;
        let mut chain = Vec::new();
        for (i, n) in self.built.nodes.iter().enumerate() {
            if n.dom != Some(next) { continue; }
            if n.spec.display_none { return Some(SvgTextMetrics::default()); }
            chain.push(n);
            if i == self.built.root { break; }
            next = doc.parent(next)?;
        }
        let Kind::Text(text) = &chain.first()?.kind else { return None };
        // Stroke width (the only use of viewport diagonal here) does
        // not enter character advances or the geometry of glyph cells.
        let mut props = Props::default();
        for n in chain.iter().rev() {
            props = props.inherit(&n.spec, 0.0);
        }
        let rotation = text.rotation();
        let physical = |p| rotation.map_or(p, |m| transform_point(&m, p));
        let mut result = SvgTextMetrics { rotation: rotation.map_or(0.0, |m| m[1] * 90.0), ..Default::default() };
        let mut shift = 0.0;
        for run in layout_text(fonts, text, &props, 0.0) {
            let chunk = &text.chunks[run.chunk];
            if run.chunk == 0 || chunk.x.is_some() || chunk.breaks > 0 {
                shift = run.baseline_shift(fonts, text);
            }
            if chunk.dom != node && !doc.is_ancestor(node, chunk.dom) { continue; }
            let start = result.count;
            result.count += utf16_len(&run.text);
            if range.is_empty() || range.end <= start || range.start >= result.count { continue; }
            let fm = fonts.metrics(run.style.font, run.style.props.font_size);
            let prior_length = result.length;
            let full = range.start <= start && range.end >= result.count;
            let path = text.path(run.chunk);
            let mut include = |index, x, width| {
                result.length += width;
                let x = run.x + x;
                let cell = Rect::new(x, run.y - fm.ascent, width, fm.ascent + fm.descent);
                // dominant-baseline aligns the cell, not the pen.
                let y = run.y - shift;
                if let Some(path) = path {
                    let Some(m) = path.matrix(x + width * 0.5) else { return };
                    let m = rotation.map_or(m, |r| crate::units::multiply(&r, &m));
                    if result.bounds.is_none() {
                        result.start = transform_point(&m, Point { x, y });
                        result.rotation = m[1].atan2(m[0]).to_degrees();
                        if result.rotation == -180.0 { result.rotation = 180.0; }
                    }
                    result.end = transform_point(&m, Point { x: x + width, y });
                    if let Some(p) = point {
                        if in_cell(p, &m, cell) { result.hit = Some(index); }
                    }
                    let bounds = crate::units::transform_rect_bounds(&m, cell);
                    result.bounds = Some(result.bounds.map_or(bounds, |r| r.union(&bounds)));
                    return;
                }
                let cell = text.physical_bounds(cell);
                if result.bounds.is_none() { result.start = physical(Point { x, y }); }
                result.end = physical(Point { x: x + width, y });
                result.bounds = Some(result.bounds.map_or(cell, |r| r.union(&cell)));
                if point.is_some_and(|p| cell.contains(p.x, p.y)) { result.hit = Some(index); }
            };
            // Contiguous runs need no extra per-glyph buffer for a box.
            if path.is_none() && point.is_none() && run.gap == 0.0 && full {
                include(start, 0.0, run.width);
            } else {
                each_cluster(fonts, &run, start, &range, include);
                // Keep kerning in the advance, excluding inserted gaps.
                if full { result.length = prior_length + run.width; }
            }
        }
        Some(result)
    }
}

fn utf16_len(s: &str) -> usize {
    if s.is_ascii() { s.len() } else { s.encode_utf16().count() }
}

/// Never shape a prefix in isolation. Characters forming a single
/// ligature or a base and its marks address the same typographic cell.
pub(crate) fn each_cluster(fonts: &FontContext, run: &TextRun, index: usize, range: &Range<usize>,
    mut include: impl FnMut(usize, f32, f32))
{
    visit_clusters(fonts, run, index, range, |indices, x, width, _| include(indices.start, x, width));
}

pub(crate) fn in_cell(p: Point, m: &rabbithole_gfx::Matrix, cell: Rect) -> bool {
    let Some(inv) = crate::units::invert(m) else { return false };
    let p = transform_point(&inv, p);
    cell.contains(p.x, p.y)
}

pub(crate) fn on_path(fonts: &FontContext, run: &TextRun, path: &crate::text_path::TextPath,
    mut include: impl FnMut(Range<usize>, rabbithole_gfx::Matrix, &[rabbithole_gfx::ShapedGlyph]))
{
    visit_clusters(fonts, run, 0, &(0..usize::MAX), |indices, x, width, glyphs| {
        if let Some(m) = path.matrix(run.x + x + width * 0.5) {
            include(indices, m, glyphs);
        }
    });
}

fn visit_clusters(fonts: &FontContext, run: &TextRun, mut index: usize, range: &Range<usize>,
    mut include: impl FnMut(Range<usize>, f32, f32, &[rabbithole_gfx::ShapedGlyph]))
{
    let mut glyphs = run.glyphs(fonts);
    // A shaper may emit clusters in visual order. Keep the pen positions
    // and walk them in text order for DOM indexing.
    if !glyphs.is_sorted_by_key(|g| g.byte_index) { glyphs.sort_unstable_by_key(|g| g.byte_index); }
    let mut i = 0;
    while i < glyphs.len() && index < range.end {
        let start = i;
        let first = glyphs[i].byte_index;
        let mut left = glyphs[i].x;
        let mut right = left;
        while i < glyphs.len() && glyphs[i].byte_index == first {
            left = left.min(glyphs[i].x);
            right = right.max(glyphs[i].x + glyphs[i].advance);
            i += 1;
        }
        let end = glyphs.get(i).map_or(run.text.len(), |g| g.byte_index);
        // The shaper can consume a leading direction control without
        // emitting a glyph. It addresses the first visible cell too.
        let begin = if start == 0 { 0 } else { first };
        let Some(cluster) = run.text.get(begin..end) else { break };
        let next = index + utf16_len(cluster);
        if next > range.start {
            include(index..next, left * run.scale_x, (right - left) * run.scale_x, &glyphs[start..i]);
        }
        index = next;
    }
}
