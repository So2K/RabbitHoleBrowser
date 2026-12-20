//! Computed values of the SVG painting properties, which the style system
//! keeps as the declared tokens of each element (`ComputedStyle::svg_props`)
//! for the SVG renderer: inheritance and the computed forms are applied
//! here.

use super::{color_css, images, tokens_to_css};
use rabbithole_css::Token;
use rabbithole_style::values::{self, LengthValue};
use rabbithole_style::ComputedStyle;

/// (property, inherited, initial computed value).
const PROPS: &[(&str, bool, &str)] = &[
    ("d", false, "none"),
    ("fill", true, "rgb(0, 0, 0)"),
    ("fill-color", true, "rgb(0, 0, 0)"),
    ("fill-opacity", true, "1"),
    ("fill-rule", true, "nonzero"),
    ("stroke", true, "none"),
    ("stroke-color", true, "rgba(0, 0, 0, 0)"),
    ("stroke-width", true, "1px"),
    ("stroke-opacity", true, "1"),
    ("stroke-linecap", true, "butt"),
    ("stroke-linejoin", true, "miter"),
    ("stroke-miterlimit", true, "4"),
    ("stroke-dasharray", true, "none"),
    ("stroke-dashoffset", true, "0px"),
    ("text-anchor", true, "start"),
    ("marker-start", true, "none"),
    ("marker-mid", true, "none"),
    ("marker-end", true, "none"),
    ("paint-order", true, "normal"),
    ("clip-rule", true, "nonzero"),
    ("color-interpolation-filters", true, "linearrgb"),
    ("color-interpolation", true, "srgb"),
    ("vector-effect", false, "none"),
    ("path-length", false, "none"),
    ("stop-color", false, "rgb(0, 0, 0)"),
    ("stop-opacity", false, "1"),
    ("flood-color", false, "rgb(0, 0, 0)"),
    ("flood-opacity", false, "1"),
    ("lighting-color", false, "rgb(255, 255, 255)"),
];

/// Whether `prop` is one of these properties.
pub(super) fn handles(prop: &str) -> bool {
    // (Cheap rejection: every name starts with one of these letters.)
    matches!(prop.as_bytes().first(), Some(b'd' | b'f' | b's' | b't' | b'p' | b'c' | b'v' | b'l' | b'm')) && PROPS.iter().any(|p| p.0 == prop)
}

/// The computed value of `prop` for an element whose style is `chain[0]`,
/// `chain[1..]` being its ancestors' styles (nearest first).
pub(super) fn computed(prop: &str, chain: &[(std::rc::Rc<ComputedStyle>, Option<String>)]) -> Option<String> {
    let &(_, inherited, initial) = PROPS.iter().find(|p| p.0 == prop)?;
    let styles = if inherited { chain } else { &chain[..chain.len().min(1)] };
    let paint = rabbithole_style::cascade::svg_paint_for_color(prop).unwrap_or(prop);
    let channel = rabbithole_style::cascade::svg_color_for_paint(paint);
    let mut layer = None;
    for (s, attribute) in styles {
        if let Some(key) = channel.filter(|_| layer.is_none()) {
            if let Some((_, tokens)) = s.svg_props.iter().find(|(n, _)| n == key) {
                layer = color(tokens, &chain[0].0).or_else(|| {
                    values::is_ident(tokens, "initial").then(|| {
                        if paint == "fill" { "rgb(0, 0, 0)" } else { "rgba(0, 0, 0, 0)" }.to_string()
                    })
                });
                if prop != paint && layer.is_some() { return layer; }
            }
        }
        // CSS, else the element's presentation attribute.
        let attr_tokens;
        let declared = s.svg_props.iter().find(|(n, _)| n == paint);
        let tokens = match declared {
            Some((_, t)) => t.as_slice(),
            None => match attribute {
                Some(a) if prop == "d" => return Some(super::shapes::computed_path(a)),
                Some(a) => {
                    attr_tokens = rabbithole_css::Tokenizer::tokenize(a);
                    &attr_tokens
                }
                None => continue,
            },
        };
        if let Some(v) = serialize(paint, tokens, s) {
            if prop != paint {
                let parts = values::components(tokens);
                return Some(parts.last().and_then(|c| color(c, &chain[0].0))
                    .unwrap_or_else(|| "rgba(0, 0, 0, 0)".into()));
            }
            if let Some(layer) = layer {
                if let Some(url) = values::components(tokens).first().and_then(|c| paint_url(c)) {
                    return Some(format!("{url} {layer}"));
                }
                return Some(layer);
            }
            return Some(v);
        }
        if declared.is_none() { continue; }
        // An invalid attribute is ignored. CSS keywords follow inheritance.
        match tokens_to_css(tokens).trim().to_ascii_lowercase().as_str() {
            "inherit" => continue,
            "unset" if inherited => continue,
            _ => break,
        }
    }
    Some(layer.unwrap_or_else(|| initial.to_string()))
}

fn number(v: f32) -> String {
    images::number(v)
}

fn color(tokens: &[Token], s: &ComputedStyle) -> Option<String> {
    use rabbithole_style::color_model::{Abs, Spec};
    let comps = values::components(tokens);
    let [c] = comps.as_slice() else { return None };
    let abs = Spec::parse(c)?.resolve(Some(&Abs::from_gfx(s.color)))?;
    Some(if abs.legacy { color_css(abs.to_gfx()) } else { abs.to_css() })
}

fn length(c: &[Token], s: &ComputedStyle) -> Option<String> {
    if let [Token::Number(n, _)] = c {
        return Some(format!("{}px", number(*n as f32)));
    }
    let font = s.computed_font_size();
    Some(match values::parse_length(c)? {
        LengthValue::Px(v) => format!("{}px", number(v)),
        LengthValue::Em(v) => format!("{}px", number(v * font)),
        LengthValue::Percent(p) => format!("{}%", number(p)),
        _ => return None,
    })
}

pub(super) fn marker(tokens: &[Token]) -> Option<String> {
    let tokens = rabbithole_css::function::trim(tokens);
    if rabbithole_style::cascade::svg_marker_value(tokens)?.is_none() { return Some("none".into()); }
    paint_url(tokens)
}

fn paint_url(tokens: &[Token]) -> Option<String> {
    let url = rabbithole_style::cascade::svg_paint_url(tokens)?;
    if matches!(tokens.first(), Some(Token::Function(_))) {
        return rabbithole_style::specified_math::url_css(tokens, &tokens_to_css);
    }
    Some(format!("url({})", tokens_to_css(&[Token::String(url.to_owned())])))
}

fn serialize(prop: &str, tokens: &[Token], s: &ComputedStyle) -> Option<String> {
    let comps = values::components(tokens);
    let one = |k: &[&str]| match comps.as_slice() {
        [c] => values::ident(c).filter(|v| k.contains(&v.as_str())),
        _ => None,
    };
    match prop {
        "d" => rabbithole_style::cascade::svg_path_string(tokens).map(super::shapes::computed_path),
        "fill" | "stroke" => {
            if let Some(value) = one(&["none", "context-fill", "context-stroke"]) {
                return Some(value);
            }
            if let Some(url) = comps.first().and_then(|c| paint_url(c)) {
                return match &comps[1..] {
                    [] => Some(url),
                    [c] if values::is_ident(c, "none") => Some(format!("{url} none")),
                    rest => color(&rest.concat(), s).map(|c| format!("{url} {c}")),
                };
            }
            color(tokens, s)
        }
        "stop-color" | "flood-color" | "lighting-color" => color(tokens, s),
        "fill-opacity" | "stroke-opacity" | "stop-opacity" | "flood-opacity" => match comps.as_slice() {
            [[Token::Number(n, _)]] => Some(number((*n as f32).clamp(0.0, 1.0))),
            [[Token::Percentage(p)]] => Some(number((p / 100.0).clamp(0.0, 1.0))),
            _ => None,
        },
        "stroke-miterlimit" => match comps.as_slice() {
            [[Token::Number(n, _)]] if *n >= 0.0 => Some(number(*n as f32)),
            _ => None,
        },
        "path-length" if one(&["none"]).is_some() => Some("none".into()),
        "path-length" => match comps.as_slice() {
            [c] => length(c, s).filter(|v| !v.starts_with('-')),
            _ => None,
        },
        "stroke-width" | "stroke-dashoffset" | "stroke-dasharray" => {
            let ctx = values::LengthContext { font_size: s.unzoomed_font_size(), zoom: 1.0, ..values::calc_context() };
            let lengths = rabbithole_style::cascade::svg_stroke_lengths(prop, tokens, &ctx)?;
            if lengths.is_empty() { return Some("none".into()); }
            Some(lengths.iter().map(super::position_css).collect::<Vec<_>>().join(", "))
        }
        "fill-rule" | "clip-rule" => one(&["nonzero", "evenodd"]),
        "stroke-linecap" => one(&["butt", "round", "square"]),
        // (Other keywords are kept as declared.)
        "stroke-linejoin" => match comps.as_slice() { [c] => values::ident(c).filter(|k| !matches!(k.as_str(), "inherit" | "initial" | "unset" | "revert" | "revert-layer")), _ => None },
        "text-anchor" => one(&["start", "middle", "end"]),
        "vector-effect" => one(&["none", "non-scaling-stroke"]),
        "color-interpolation-filters" | "color-interpolation" => one(&["auto", "srgb", "linearrgb"]),
        "marker-start" | "marker-mid" | "marker-end" => marker(tokens),
        "paint-order" => rabbithole_style::cascade::svg_paint_order(tokens).map(|(css, _)| css.to_string()),
        _ => None,
    }
}

/// Only the outer SVG has a CSS layout box.
pub(super) fn interior(doc: &rabbithole_dom::Document, node: rabbithole_dom::NodeId) -> bool {
    let svg = |n| doc.element(n).is_some_and(|e| e.ns == rabbithole_dom::Namespace::Svg);
    svg(node) && doc.parent(node).is_some_and(svg)
}

/// Serialize computed geometry in SVG user units.
pub(super) fn geometry_css(s: &ComputedStyle, length: rabbithole_style::Length) -> String {
    use rabbithole_style::Length;
    let zoom = s.effective_zoom;
    match length {
        Length::Px(v) => super::px(v / zoom),
        Length::Calc(v, p) => super::position_css(&Length::Calc(v / zoom, p)),
        Length::Math(_) if zoom != 1.0 => super::unzoom_css(&super::position_css(&length), zoom),
        _ => super::position_css(&length),
    }
}

/// Resolve geometry lengths against the nearest SVG viewport. A hidden
/// shape, a non-sizing element or a Typed OM read keeps the computed value.
pub(super) fn size(
    node: rabbithole_dom::NodeId, tag: &str, prop: &str, attr: Option<&str>, s: &ComputedStyle, stage: super::ValueStage,
) -> String {
    use rabbithole_style::{Display, Length};
    let applies = matches!(tag, "rect" | "image" | "foreignObject");
    let css = s.svg_length(prop);
    let length = css.or_else(|| {
        if !applies && !matches!(tag, "symbol" | "use") { return None; }
        let tokens = rabbithole_css::Tokenizer::tokenize(attr?.trim());
        if !matches!(tokens.as_slice(), [Token::Number(..) | Token::Dimension(..) | Token::Percentage(_)]) { return None; }
        let ctx = values::LengthContext { font_size: s.unzoomed_font_size(), zoom: 1.0, ..values::calc_context() };
        let l = values::parse_length_opts(&tokens, true)?.resolve(&ctx);
        matches!(l, Length::Px(v) | Length::Percent(v) if v.is_finite() && v >= 0.0).then_some(l)
    }).unwrap_or(Length::Auto);
    if !matches!(length, Length::Px(_)) && applies && stage == super::ValueStage::Resolved && !matches!(s.display, Display::None | Display::Contents) {
        if let Some((w, h)) = super::with_env(|env| env.svg_viewport(node)) {
            let base = if prop == "width" { w } else { h };
            let value = if css.is_some() { s.resolve_svg_length(length, Some(base)).unwrap_or(0.0) } else { length.resolve_or_zero(base) };
            return super::px(value.max(0.0));
        }
    }
    if css.is_some() { geometry_css(s, length) } else { super::position_css(&length) }
}

/// The geometry properties and `transform`, mapped from the presentation
/// attributes of the SVG elements they apply to (the cascade leaves them
/// to the renderer): the attribute's value when no CSS value is set.
pub(super) fn geometry_attribute(tag: &str, prop: &str, attr: &dyn Fn(&str) -> Option<String>, s: &ComputedStyle) -> Option<String> {
    let mapped = match prop {
        "cx" | "cy" => matches!(tag, "circle" | "ellipse"),
        "r" => tag == "circle",
        "rx" | "ry" => matches!(tag, "rect" | "ellipse"),
        "x" | "y" => matches!(tag, "rect" | "image" | "foreignObject" | "svg" | "symbol" | "use"),
        "width" | "height" => matches!(tag, "rect" | "image" | "foreignObject" | "symbol" | "use"),
        "transform" => true,
        _ => false,
    };
    if !mapped {
        return None;
    }
    if prop == "transform" {
        if s.transform_specified || !s.transform.is_empty() {
            return None;
        }
        let name = match tag {
            "linearGradient" | "radialGradient" => "gradientTransform",
            "pattern" => "patternTransform",
            "svg" => return None,
            _ => "transform",
        };
        let m = rabbithole_style::cascade::svg_transform_matrix(&attr(name)?)?;
        let parts: Vec<String> = m.iter().map(|v| number(*v as f32)).collect();
        return Some(format!("matrix({})", parts.join(", ")));
    }
    if s.svg_length(prop).is_some() { return None; }
    let tokens = rabbithole_css::Tokenizer::tokenize(&attr(prop)?);
    let comps = values::components(&tokens);
    let [c] = comps.as_slice() else { return None };
    let v = length(c, s)?;
    // (Negative radii and sizes are invalid.)
    (!(matches!(prop, "r" | "rx" | "ry" | "width" | "height") && v.starts_with('-'))).then_some(v)
}
