//! Selection ink for inline SVG text. Keep the existing tree for
//! selection-only changes, including while its raster is offscreen.

use crate::incremental::IncrementalState;
use crate::present::PendingSvg;
use rabbithole_dom::{Document, Namespace, NodeId};
use rabbithole_gfx::Image;
use rabbithole_style::highlight::SelectionStyles;
use rabbithole_style::values::ColorValue;
use rabbithole_style::{StyledTree, UserSelect};
use rabbithole_svg::SelectedText;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(crate) type Selections = HashMap<NodeId, HashMap<NodeId, SelectedText>>;

fn selected(doc: &Document, styles: &StyledTree, incr: &IncrementalState, highlights: &SelectionStyles) -> Selections {
    let mut roots = Selections::new();
    if !highlights.by_element.values().any(|h| h.svg_fill.is_some() || h.svg_stroke.is_some()) { return roots; }
    let Some(selection) = doc.selection() else { return roots };
    for (node, start, end) in doc.text_in_range(selection.start, selection.end) {
        let Some(owner) = doc.parent(node) else { continue };
        let Some(el) = doc.element(owner) else { continue };
        if el.ns != Namespace::Svg || !matches!(el.tag.as_str(), "text" | "tspan" | "textPath" | "textpath" | "a") { continue; }
        let Some(style) = styles.get(owner) else { continue };
        if style.user_select == UserSelect::None { continue; }
        let Some(h) = highlights.by_element.get(&owner) else { continue };
        if h.svg_fill.is_none() && h.svg_stroke.is_none() { continue; }
        let Some(root) = doc.ancestor_or_self(owner, |n| incr.svg_trees.contains_key(&n)) else { continue };
        let resolve = |value| match value {
            ColorValue::Color(c) => c,
            ColorValue::CurrentColor => h.color.unwrap_or(style.color),
        };
        let partial = start != 0 || node == selection.end.node && doc.text(node).is_some_and(|s| end < s.encode_utf16().count());
        roots.entry(root).or_default().insert(node, SelectedText {
            fill: h.svg_fill.map(resolve),
            stroke: h.svg_stroke.map(resolve),
            range: partial.then_some((start as u32, end as u32)),
        });
    }
    roots
}

pub(crate) fn update(doc: &Document, styles: &StyledTree, incr: &mut IncrementalState,
    images: &HashMap<NodeId, Arc<Image>>, highlights: Option<&SelectionStyles>)
{
    if incr.svg_selection.is_none() && (incr.svg_trees.is_empty() || highlights.is_none_or(|h| !h.any)) {
        return;
    }
    let next = highlights.filter(|h| h.any && !incr.svg_trees.is_empty())
        .map(|h| selected(doc, styles, incr, h)).unwrap_or_default();
    if next.is_empty() && incr.svg_selection.is_none() { return; }
    let mut changed = HashSet::new();
    if let Some(old) = &incr.svg_selection {
        for (root, marks) in &next {
            if old.get(root) != Some(marks) { changed.insert(*root); }
        }
        changed.extend(old.keys().filter(|root| !next.contains_key(root)).copied());
    } else {
        changed.extend(next.keys().copied());
    }
    if changed.is_empty() { return; }
    incr.svg_selection = (!next.is_empty()).then(|| Box::new(next));
    for pending in &incr.pending_svgs {
        if images.get(&pending.node).is_some_and(|image| Arc::ptr_eq(image, &pending.placeholder)) {
            changed.remove(&pending.node);
        }
    }
    for node in changed {
        let (Some(svg), Some(image)) = (incr.svg_trees.get(&node), images.get(&node)) else { continue };
        incr.pending_svgs.push(PendingSvg { node, placeholder: image.clone(), tree: svg.tree.clone(), kind: svg.kind });
    }
}

pub(crate) fn offsets(doc: &Document, source: NodeId, shown: &[&str], (start, end): (u32, u32))
    -> Vec<Option<std::ops::Range<usize>>>
{
    use rabbithole_layout::selection::{align_fragments, selected_bytes};
    let Some(data) = doc.text(source) else { return Vec::new() };
    let offsets = align_fragments(data, shown);
    shown.iter().zip(offsets).map(|(text, indices)| {
        let (left, right) = selected_bytes(text, &indices, start, end)?;
        Some(text[..left].encode_utf16().count()..text[..right].encode_utf16().count())
    }).collect()
}
