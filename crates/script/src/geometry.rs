//! GeometryUtils bindings. Dictionary conversion happens before the host
//! takes a layout snapshot, so no script runs between the two endpoints.

use crate::env::with_env;
use crate::host::{arg, frame_id_of, node_of, with_doc};
use rabbithole_css::PseudoElement;
use rabbithole_dom::{Document, NodeId};
use rabbithole_js::{JsResult, Realm, Value};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Margin,
    Border,
    Padding,
    Content,
}

#[derive(Clone, Copy)]
pub struct Node {
    pub frame: Option<u64>,
    pub id: NodeId,
    pub pseudo: Option<PseudoElement>,
    pub area: Area,
}

#[derive(Debug)]
pub enum Error {
    NoBox,
    CrossOrigin,
}

fn endpoint(realm: &mut Realm, args: &[Value]) -> JsResult<Option<Node>> {
    let Some(n) = node_of(realm, &arg(args, 0)) else {
        return Err(realm.throw_type_error("Expected a geometry node."));
    };
    let frame = frame_id_of(n.doc);
    if n.doc != 0 && frame.is_none() {
        return Ok(None);
    }
    let valid = with_doc(n.doc, |d| n.node < d.nodes.len()
        && (n.node == Document::ROOT || d.element(n.node).is_some() || d.is_text(n.node)));
    if !valid {
        return Err(realm.throw_type_error("Expected a geometry node."));
    }
    // SVG graphics use their own bounding box and screen CTM in svg.js.
    // Keep the original frame identity for the document security checks.
    if arg(args, 1).as_number() == Some(4.0) && with_doc(n.doc, |d| d.element(n.node).is_some_and(|e| e.ns == rabbithole_dom::Namespace::Svg)) {
        return Ok(Some(Node { frame, id: Document::ROOT, pseudo: None, area: Area::Border }));
    }
    let pseudo = match arg(args, 1).as_number() {
        Some(0.0) => None,
        Some(1.0) => Some(PseudoElement::Before),
        Some(2.0) => Some(PseudoElement::After),
        _ => return Ok(None),
    };
    let area = match arg(args, 2).as_number() {
        Some(0.0) => Area::Border,
        Some(1.0) => Area::Padding,
        Some(2.0) => Area::Content,
        Some(3.0) => Area::Margin,
        _ => return Err(realm.throw_type_error("Expected a CSS box type.")),
    };
    Ok(Some(Node { frame, id: n.node, pseudo, area }))
}

/// Two (node, pseudo, box) triples, followed by either no coordinates
/// (getBoxQuads), a point or the four corners of a quad.
pub(crate) fn read(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    if !matches!(args.len(), 6 | 8 | 14) {
        return Err(realm.throw_type_error("Invalid geometry arguments."));
    }
    let viewport = args.len() == 6 && args[3].is_null();
    let from = endpoint(realm, args)?;
    let to = if viewport { None } else { endpoint(realm, &args[3..])? };
    let mut points = [[0.0; 2]; 4];
    for (out, pair) in points.iter_mut().zip(args[6..].chunks_exact(2)) {
        *out = [pair[0].as_number().unwrap_or(f64::NAN), pair[1].as_number().unwrap_or(f64::NAN)];
    }
    let input = (args.len() > 6).then_some(&points[..(args.len() - 6) / 2]);
    let result = match from {
        None if input.is_none() => Ok(Vec::new()),
        Some(from) if viewport || to.is_some() => with_env(|env| env.geometry(from, to, input)),
        _ => Err(Error::NoBox),
    };
    match result {
        Ok(out) => Ok(realm.new_array_value(out.into_iter().flatten().map(Value::Number).collect())),
        Err(Error::NoBox) => Err(crate::misc::dom_exception(realm, "NotFoundError", "The node has no box.")),
        Err(Error::CrossOrigin) => Err(crate::misc::dom_exception(realm, "SecurityError", "The frame path crosses an origin boundary.")),
    }
}
