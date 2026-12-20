//! Shared clip geometry for SVG painting and pointer hit testing.

use crate::parse::{Built, Kind, Node};
use crate::style::{ClipRef, PaintSpec, Props};
use crate::units::{multiply, translate};
use rabbithole_gfx::raster::ClipShape;
use rabbithole_gfx::{FillRule, Matrix, Rect, IDENTITY};
use rabbithole_style::{ClipPath, ShapeBox};

/// Bound both nesting and the total work when a graph of clip paths
/// reuses the same subtrees many times.
const MAX_DEPTH: usize = 16;
const MAX_PARTS: usize = 8192;
const MAX_SEGMENTS: usize = 1 << 18;

struct Resolver<'a> {
    tree: &'a Built,
    viewport: Rect,
    stack: Vec<usize>,
    parts: usize,
    segments: usize,
}

fn empty() -> ClipShape<'static> {
    ClipShape::Union(Vec::new())
}

pub fn for_node<'a>(tree: &'a Built, node: &Node, props: &Props, viewport: (f32, f32)) -> Option<ClipShape<'a>> {
    let clip = node.spec.clip_path.as_ref()?;
    let viewport = Rect::new(0.0, 0.0, viewport.0, viewport.1);
    let mut resolver = Resolver { tree, viewport, stack: Vec::new(), parts: MAX_PARTS, segments: MAX_SEGMENTS };
    let shape = resolver.resolve(clip, node.bbox.unwrap_or(viewport), IDENTITY, props)?;
    Some(if resolver.parts == 0 { empty() } else { shape })
}

impl<'a> Resolver<'a> {
    fn resolve(&mut self, clip: &ClipRef, fill: Rect, m: Matrix, props: &Props) -> Option<ClipShape<'a>> {
        let cp = match clip {
            ClipRef::Id(id) => return self.reference(id, fill, m),
            ClipRef::Css(cp) => cp.as_ref(),
        };
        // CSS Masking 1 §3.1 maps CSS reference boxes to SVG geometry.
        let reference = |b: ShapeBox| match b {
            ShapeBox::Content | ShapeBox::Padding | ShapeBox::Fill => fill,
            ShapeBox::View => self.viewport,
            ShapeBox::Border | ShapeBox::HalfBorder | ShapeBox::Margin | ShapeBox::Stroke => {
                let e = if props.stroke != PaintSpec::None { props.stroke_width.max(0.0) / 2.0 } else { 0.0 };
                Rect::new(fill.x - e, fill.y - e, fill.w + 2.0 * e, fill.h + 2.0 * e)
            }
        };
        let (path, rule) = match cp {
            ClipPath::Url(id) => return self.reference(id, fill, m),
            ClipPath::Box(b) => (rabbithole_gfx::path::rect_path(reference(*b)), FillRule::NonZero),
            ClipPath::Shape(shape, b) => rabbithole_style::shapes::basic_shape_path(shape, reference(*b)),
        };
        Some(ClipShape::Path(path.into(), m, rule))
    }

    fn reference(&mut self, id: &str, bbox: Rect, m: Matrix) -> Option<ClipShape<'a>> {
        // A missing reference disables the clip. A real, empty clipPath
        // instead hides the clipped element.
        let &idx = self.tree.ids.get(id)?;
        let clip = &self.tree.nodes[idx];
        let Kind::ClipPath { units_bbox } = clip.kind else { return None };
        // Ignore the invalid reference that closes a cycle. The shapes
        // already encountered in the outer clip remain in effect.
        if self.stack.contains(&idx) { return None; }
        if self.stack.len() >= MAX_DEPTH || self.parts == 0 {
            return Some(empty());
        }
        self.stack.push(idx);
        let space = if units_bbox {
            multiply(&m, &[bbox.w, 0.0, 0.0, bbox.h, bbox.x, bbox.y])
        } else {
            m
        };
        let local = multiply(&space, &clip.transform);
        let rule = clip.spec.clip_rule.unwrap_or(FillRule::NonZero);
        let visible = clip.spec.visibility.unwrap_or(true);
        let mut children = Vec::new();
        for &c in &clip.children {
            if self.parts == 0 { break; }
            if let Some(shape) = self.child(c, local, rule, visible) {
                children.push(shape);
            }
        }
        let union = if children.len() == 1 { children.pop().unwrap() } else { ClipShape::Union(children) };
        // A reference on the clipPath itself uses the original target's
        // coordinates. Its children are already in the clip's own space.
        let result = self.apply(clip, union, bbox, m);
        self.stack.pop();
        Some(result)
    }

    fn child(&mut self, idx: usize, m: Matrix, rule: FillRule, visible: bool) -> Option<ClipShape<'a>> {
        if self.parts == 0 { return None; }
        self.parts -= 1;
        let node = &self.tree.nodes[idx];
        if node.spec.display_none { return None; }
        let visible = node.spec.visibility.unwrap_or(visible);
        let rule = node.spec.clip_rule.unwrap_or(rule);
        let m = multiply(&m, &node.transform);
        let shape = match &node.kind {
            Kind::Shape(path) if visible => {
                if path.len() > self.segments {
                    self.parts = 0;
                    return None;
                }
                self.segments -= path.len();
                ClipShape::Path(path.as_slice().into(), m, rule)
            }
            Kind::Text(t) if visible => {
                // Approximate text clips by their bounding box.
                let path = crate::parse::rect_path(t.approx_bbox()?, 0.0, 0.0);
                ClipShape::Path(path.into(), m, rule)
            }
            Kind::Use { href, x, y, .. } => {
                let &target = self.tree.ids.get(href)?;
                // Only a direct reference to a graphics shape is valid.
                if !matches!(self.tree.nodes[target].kind, Kind::Shape(_) | Kind::Text(_)) {
                    return None;
                }
                self.child(target, multiply(&m, &translate(*x, *y)), rule, visible)?
            }
            _ => return None,
        };
        Some(self.apply(node, shape, node.bbox.unwrap_or(self.viewport), m))
    }

    fn apply(&mut self, node: &Node, shape: ClipShape<'a>, bbox: Rect, m: Matrix) -> ClipShape<'a> {
        let Some(clip) = &node.spec.clip_path else { return shape };
        let diag = self.viewport.w.hypot(self.viewport.h) / std::f32::consts::SQRT_2;
        let props = Props::default().inherit(&node.spec, diag);
        match self.resolve(clip, bbox, m, &props) {
            Some(other) => ClipShape::Intersect(Box::new((shape, other))),
            None => shape,
        }
    }
}
