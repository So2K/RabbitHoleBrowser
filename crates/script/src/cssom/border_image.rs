//! CSS Backgrounds 3 §5. Preserve specified units for CSSOM declaration
//! blocks. Computed styles instead use the resolved nine-slice values.
use super::{css_wide, images, quad, tokens_to_css, Token};
use rabbithole_style::props::background::{border_image_fields, BORDER_IMAGE};
use rabbithole_style::{specified_math, values};

pub(super) fn handles(name: &str) -> bool {
    name == "border-image" || BORDER_IMAGE.contains(&name)
}

const INITIAL: [&str; 5] = ["none", "100%", "1", "0", "stretch"];

/// The initial values of the five longhands, in the order of `BORDER_IMAGE`.
pub(super) fn initial() -> [&'static str; 5] {
    INITIAL
}

fn field(i: usize, parts: &[&[Token]]) -> Option<String> {
    if parts.is_empty() { return Some(INITIAL[i].into()); }
    if i == 0 { return images::specified_value(BORDER_IMAGE[i], parts[0]); }
    let mut fill = false;
    let mut pieces = Vec::new();
    for &part in parts {
        if i == 1 && values::is_ident(part, "fill") {
            fill = true;
        } else if let Some(word) = values::ident(part) {
            pieces.push(word);
        } else {
            pieces.push(match specified_math::specified(BORDER_IMAGE[i], part, &tokens_to_css) {
                Some(text) => text?,
                None => tokens_to_css(part),
            });
        }
    }
    let mut result = quad(&pieces);
    if fill { result.push_str(" fill"); }
    Some(result)
}

pub(super) fn expand(tokens: &[Token]) -> Option<[String; 5]> {
    if let Some(k) = values::ident(tokens).filter(|k| css_wide(k)) {
        return Some(std::array::from_fn(|_| k.clone()));
    }
    if specified_math::pending_substitution(tokens) { return None; }
    let parts = values::components(tokens);
    let mut output = INITIAL.map(String::from);
    for (i, range) in border_image_fields("border-image", &parts)?.into_iter().enumerate() {
        if !range.is_empty() { output[i] = field(i, &parts[range])?; }
    }
    Some(output)
}

pub(super) fn specified(name: &str, tokens: &[Token]) -> Option<String> {
    if let Some(k) = values::ident(tokens).filter(|k| css_wide(k)) { return Some(k); }
    if specified_math::pending_substitution(tokens) { return Some(tokens_to_css(tokens)); }
    if name == "border-image" {
        return Some(combine(expand(tokens)?.each_ref().map(String::as_str)));
    }
    let parts = values::components(tokens);
    border_image_fields(name, &parts)?;
    field(BORDER_IMAGE.iter().position(|k| *k == name)?, &parts)
}

/// Omit initial values only where the grammar can still identify all
/// retained fields. An outset without a width requires both slashes.
pub(super) fn combine([source, slice, width, outset, repeat]: [&str; 5]) -> String {
    let mut parts = Vec::new();
    if source != INITIAL[0] { parts.push(source); }
    if slice != INITIAL[1] || width != INITIAL[2] || outset != INITIAL[3] {
        parts.push(slice);
        if width != INITIAL[2] || outset != INITIAL[3] {
            parts.push("/");
            if width != INITIAL[2] { parts.push(width); }
            if outset != INITIAL[3] { parts.extend(["/", outset]); }
        }
    }
    if repeat != INITIAL[4] { parts.push(repeat); }
    if parts.is_empty() { return INITIAL[0].into(); }
    parts.join(" ")
}
