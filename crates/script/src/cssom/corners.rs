//! Computed CSS corner shorthands and longhands.
use super::{combine_box, position_css, ComputedStyle};

fn shortest(values: &[String]) -> String {
    if let [v] = values {
        v.clone()
    } else {
        combine_box(&values.iter().map(String::as_str).collect::<Vec<_>>()).unwrap_or_default()
    }
}

pub(super) fn shapes(s: &ComputedStyle, indices: &[usize]) -> String {
    let values: Vec<_> = indices.iter().map(|&i| {
        let k = s.corner_shape[i].parameter();
        match k {
            f32::INFINITY => "superellipse(infinity)".to_string(),
            f32::NEG_INFINITY => "superellipse(-infinity)".to_string(),
            _ => format!("superellipse({k})"),
        }
    }).collect();
    shortest(&values)
}

/// Radii in each axis are compressed independently. An identical vertical
/// sequence is implicit. Preserve percentage and math values.
pub(super) fn radii(s: &ComputedStyle, indices: &[usize]) -> String {
    let x = shortest(&indices.iter().map(|&i| position_css(&s.border_radii[i].0)).collect::<Vec<_>>());
    let y = shortest(&indices.iter().map(|&i| position_css(&s.border_radii[i].1)).collect::<Vec<_>>());
    if x == y { x } else if indices.len() == 1 { format!("{x} {y}") } else { format!("{x} / {y}") }
}

use super::{arg_str, css_wide, tokens_to_css, DeclList, JsResult, Realm, Token, Value};
use rabbithole_style::{props::corners::{self as groups, Shorthand}, specified_math, values};

fn radius_text(tokens: &[Token]) -> Option<String> {
    match tokens {
        [Token::Number(0.0, _)] => Some("0px".into()),
        [Token::Dimension(n, unit)] => Some(tokens_to_css(&[Token::Dimension(*n, unit.to_ascii_lowercase())])),
        _ => specified_math::specified("width", tokens, &tokens_to_css).unwrap_or_else(|| Some(tokens_to_css(tokens))),
    }
}

fn one_radius(x: String, y: String) -> String {
    if x == y { x } else { format!("{x} {y}") }
}

fn join(shape: &str, radius: String, computed: bool) -> String {
    if shape.is_empty() || shape == "round" || (computed && shape == "superellipse(1)") {
        radius
    } else if radius == "0px" {
        shape.to_string()
    } else {
        format!("{shape} {radius}")
    }
}

pub(super) fn expand(group: Shorthand, tokens: &[Token]) -> Option<Vec<(&'static str, String)>> {
    if specified_math::pending_substitution(tokens) {
        return None;
    }
    let parts = values::components(tokens);
    if let [v] = parts.as_slice() {
        if let Some(k) = values::ident(v).filter(|k| css_wide(k)) {
            return Some(group.longhands().map(|name| (name, k.clone())).collect());
        }
    }
    let parsed = groups::parse(group, &parts, &values::calc_context())?;
    let mut list = Vec::with_capacity(group.corners.len() * if group.shapes { 2 } else { 1 });
    for (corner, value) in group.corners.iter().zip(parsed) {
        let radius = match (value.x, value.y) {
            (Some((x, _)), Some((y, _))) => one_radius(radius_text(x)?, radius_text(y)?),
            _ => "0px".into(),
        };
        list.push((corner.radius, radius));
        if group.shapes {
            let shape = match value.shape {
                Some((v, _)) => super::specified_value(corner.shape, v)?,
                None => "round".into(),
            };
            list.push((corner.shape, shape));
        }
    }
    Some(list)
}

/// Build the shortest shorthand that preserves both axes. Splitting
/// components with the tokenizer keeps spaces inside math expressions.
fn combine(group: Shorthand, values: &[&str]) -> Option<String> {
    let count = if group.shapes { 2 } else { 1 };
    if values.len() != group.corners.len() * count {
        return None;
    }
    if values.iter().any(|k| css_wide(k)) {
        return values.iter().all(|k| *k == values[0]).then(|| values[0].to_string());
    }
    let mut shapes = Vec::new();
    let mut horizontal = Vec::new();
    let mut vertical = Vec::new();
    for pair in values.chunks_exact(count) {
        let tokens = rabbithole_css::Tokenizer::tokenize(pair[0]);
        if specified_math::pending_substitution(&tokens) {
            return None;
        }
        let (x, y) = match values::components(&tokens).as_slice() {
            [x] => (*x, *x),
            [x, y] => (*x, *y),
            _ => return None,
        };
        horizontal.push(tokens_to_css(x));
        vertical.push(tokens_to_css(y));
        if let [_, shape] = pair {
            if specified_math::pending_substitution(&rabbithole_css::Tokenizer::tokenize(shape)) {
                return None;
            }
            shapes.push(shape.to_string());
        }
    }
    let x = shortest(&horizontal);
    let y = shortest(&vertical);
    let radius = if group.corners.len() == 1 || x == y { one_radius(x, y) } else { format!("{x} / {y}") };
    Some(join(&shortest(&shapes), radius, false))
}

pub(super) fn specified(group: Shorthand, tokens: &[Token]) -> Option<String> {
    if specified_math::pending_substitution(tokens) {
        return Some(tokens_to_css(tokens));
    }
    let parts = expand(group, tokens)?;
    combine(group, &parts.iter().map(|(_, v)| v.as_str()).collect::<Vec<_>>())
}

pub(super) fn computed(group: Shorthand, s: &ComputedStyle) -> String {
    let indices: Vec<_> = group.indices(s).collect();
    let radius = radii(s, &indices);
    if group.shapes { join(&shapes(s, &indices), radius, true) } else { radius }
}

pub(super) fn value(list: &DeclList, group: Shorthand) -> Option<(String, bool)> {
    let parts = group.longhands().map(|k| list.direct(k)).collect::<Option<Vec<_>>>()?;
    let important = parts[0].1;
    if parts.iter().any(|(_, i)| *i != important) { return None; }
    let value = combine(group, &parts.iter().map(|(v, _)| *v).collect::<Vec<_>>())?;
    Some((value, important))
}

/// Keep logical and physical declarations in their original order. Only
/// serialize a group back into a shorthand if its components are adjacent.
pub(super) fn contiguous(items: &[(String, String, bool)]) -> Option<(&'static str, usize, String)> {
    let (key, _, priority) = items.first()?;
    if !key.starts_with("border-") || !key.ends_with("-radius") { return None; }
    for &name in groups::SHORTHANDS {
        let group = groups::shorthand(name)?;
        let n = group.corners.len() * if group.shapes { 2 } else { 1 };
        if n > items.len() || !group.longhands().zip(items).all(|(k, (n, _, i))| k == n && priority == i) {
            continue;
        }
        let texts = items[..n].iter().map(|(_, v, _)| v.as_str()).collect::<Vec<_>>();
        if let Some(v) = combine(group, &texts) {
            return Some((name, n, v));
        }
    }
    None
}

/// Rule blocks share the native mapping and serializer with inline styles.
pub(crate) fn rule_value(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let name = arg_str(realm, args, 0)?;
    if name.is_empty() {
        // Adjacent (name, value) pairs of the same priority in a rule block.
        let mut items = Vec::new();
        for i in (1..args.len().min(17)).step_by(2) {
            items.push((arg_str(realm, args, i)?, arg_str(realm, args, i + 1)?, false));
        }
        let Some((short, n, v)) = contiguous(&items) else { return Ok(Value::Null) };
        return Ok(realm.new_array_value(vec![Value::str(short), Value::Number(n as f64), Value::str(&v)]));
    }
    let group = groups::shorthand(&name);
    if args.len() == 1 {
        let keys = if let Some(g) = group {
            g.longhands().map(Value::str).collect()
        } else if let Some(names) = super::box_longhands(&name) {
            names.iter().map(|k| Value::str(k)).collect()
        } else {
            return Ok(Value::Null);
        };
        return Ok(realm.new_array_value(keys));
    }
    let mut texts = Vec::new();
    for i in 1..args.len() {
        texts.push(arg_str(realm, args, i)?);
    }
    let values = texts.iter().map(String::as_str).collect::<Vec<_>>();
    let value = match group {
        Some(g) => combine(g, &values),
        None => super::combine_box(&values),
    };
    Ok(value.map_or(Value::Null, |v| Value::str(&v)))
}
