//! CSSOM serialization of the outline properties (CSS Basic UI 4 §5).
use super::textdecor::{deferred, length_percentage};
use super::{css_wide, specified_color};
use rabbithole_css::Token;
use rabbithole_style::values::{components, ident};

fn length(name: &str, c: &[Token]) -> Option<String> {
    if matches!(c, [Token::Percentage(_)]) {
        return None;
    }
    length_percentage(name, c)
}

fn width(c: &[Token]) -> Option<String> {
    if let Some(k) = ident(c).map(|k| k.to_ascii_lowercase()) {
        return matches!(k.as_str(), "thin" | "medium" | "thick").then_some(k);
    }
    if matches!(c, [Token::Dimension(v, _)] if *v < 0.0) {
        return None;
    }
    length("outline-width", c)
}

fn style(c: &[Token]) -> Option<String> {
    let k = ident(c)?.to_ascii_lowercase();
    matches!(k.as_str(), "auto" | "none" | "dotted" | "dashed" | "solid" | "double" | "groove" | "ridge" | "inset" | "outset").then_some(k)
}

/// The specified value of an outline property: `None` when `name` is not
/// one, `Some(None)` when `tokens` are invalid, else its serialization.
pub(super) fn specified(name: &str, tokens: &[Token]) -> Option<Option<String>> {
    if !matches!(name, "outline" | "outline-width" | "outline-style" | "outline-offset") || deferred(tokens) {
        return None;
    }
    let parts = components(tokens);
    if let [c] = parts.as_slice() {
        if let Some(k) = ident(c).filter(|k| css_wide(&k.to_ascii_lowercase())) {
            return Some(Some(k.to_ascii_lowercase()));
        }
    }
    Some(match (name, parts.as_slice()) {
        ("outline-width", [c]) => width(c),
        ("outline-style", [c]) => style(c).filter(|k| k != "hidden"),
        ("outline-offset", [c]) => match ident(c).map(|k| k.to_ascii_lowercase()).as_deref() {
            Some("inset") => Some("inset".into()),
            Some(_) => None,
            None => length("outline-offset", c),
        },
        ("outline", parts) => shorthand(parts),
        _ => None,
    })
}

/// `outline`: `<width> || <style> || <color>`, each at most once, written in
/// that order.
fn shorthand(parts: &[&[Token]]) -> Option<String> {
    let (mut w, mut s, mut col): (Option<String>, Option<String>, Option<String>) = (None, None, None);
    for c in parts {
        if let Some(v) = style(c) {
            if s.replace(v).is_some() {
                return None;
            }
        } else if let Some(v) = width(c) {
            if w.replace(v).is_some() {
                return None;
            }
        } else if let Some(v) = specified_color("outline-color", c).filter(|v| !v.eq_ignore_ascii_case("invert") && !v.eq_ignore_ascii_case("auto")) {
            if col.replace(v).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    let out: Vec<String> = [w, s, col].into_iter().flatten().collect();
    (!out.is_empty()).then(|| out.join(" "))
}
