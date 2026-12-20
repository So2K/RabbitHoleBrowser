//! CSS Paged Media 3. Page selectors have their own grammar and descriptors
//! in a page rule are not interchangeable with ordinary style properties.

use super::{arg, css_wide, tokens_to_css, JsResult, Realm, Value};
use rabbithole_css::{media::escape_ident, Token, Tokenizer};
use rabbithole_style::{color_calc, values};

fn selector(text: &str) -> Option<String> {
    let tokens = Tokenizer::tokenize(text);
    if tokens.iter().all(|t| matches!(t, Token::Whitespace)) {
        return Some(String::new());
    }
    let mut list = String::new();
    for item in tokens.split(|t| matches!(t, Token::Comma)) {
        let start = item.iter().position(|t| !matches!(t, Token::Whitespace))?;
        let end = item.iter().rposition(|t| !matches!(t, Token::Whitespace))?;
        let mut rest = &item[start..=end];
        if !list.is_empty() {
            list.push_str(", ");
        }
        if let [Token::Ident(name), tail @ ..] = rest {
            list.push_str(&escape_ident(name));
            rest = tail;
        }
        // Unlike the space around commas, whitespace within a single page
        // selector is significant, including either side of the colon.
        while !rest.is_empty() {
            let [Token::Colon, Token::Ident(pseudo), tail @ ..] = rest else { return None };
            let pseudo = pseudo.to_ascii_lowercase();
            if !matches!(pseudo.as_str(), "left" | "right" | "first" | "blank") {
                return None;
            }
            list.push(':');
            list.push_str(&pseudo);
            rest = tail;
        }
    }
    Some(list)
}

fn length(c: &[Token]) -> Option<String> {
    match c {
        [Token::Number(0.0, _)] => Some("0px".into()),
        [Token::Dimension(n, unit)] if *n >= 0.0 => {
            values::parse_length(c)?;
            Some(tokens_to_css(&[Token::Dimension(*n, unit.to_ascii_lowercase())]))
        }
        [Token::Function(f), ..] if color_calc::is_math_function(f) => {
            let tree = color_calc::parse_tree(c)?;
            (tree.ty()? == color_calc::Ty::LENGTH).then(|| tree.simplify().to_css())
        }
        _ => None,
    }
}

fn size(parts: &[&[Token]]) -> Option<String> {
    if !matches!(parts.len(), 1 | 2) {
        return None;
    }
    if let Some(first) = length(parts[0]) {
        return if parts.len() == 1 { Some(first) } else { Some(format!("{first} {}", length(parts[1])?)) };
    }
    let (mut paper, mut orientation) = (None, None);
    for c in parts {
        let k = values::ident(c)?;
        match k.as_str() {
            "auto" if parts.len() == 1 => return Some(k),
            "portrait" | "landscape" if orientation.is_none() => orientation = Some(k),
            "a3" | "a4" | "a5" | "b4" | "b5" | "jis-b4" | "jis-b5" | "letter" | "legal" | "ledger"
                if paper.is_none() => paper = Some(k),
            _ => return None,
        }
    }
    match (paper, orientation.as_deref()) {
        (Some(p), Some("landscape")) => Some(format!("{p} landscape")),
        (Some(p), _) => Some(p),
        (None, _) => orientation,
    }
}

fn descriptor(name: &str, text: &str) -> Option<String> {
    let tokens = Tokenizer::tokenize(text);
    if tokens.iter().any(|t| matches!(t, Token::Function(f) if f.eq_ignore_ascii_case("var") || f.eq_ignore_ascii_case("env"))) {
        return Some(tokens_to_css(&tokens));
    }
    let parts = values::components(&tokens);
    match (name, parts.as_slice()) {
        ("page-orientation", [c]) => values::ident(c).filter(|k| matches!(k.as_str(), "upright" | "rotate-left" | "rotate-right")),
        ("size", [c]) if values::ident(c).is_some_and(|k| css_wide(&k)) => values::ident(c),
        ("size", _) => size(&parts),
        _ => None,
    }
}

pub(crate) fn page_selector(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let text = realm.to_rust_string(arg(args, 0))?;
    Ok(selector(&text).map_or(Value::Null, |s| Value::str(&s)))
}

pub(crate) fn page_descriptor(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let name = realm.to_rust_string(arg(args, 0))?;
    let text = realm.to_rust_string(arg(args, 1))?;
    Ok(descriptor(&name, &text).map_or(Value::Null, |s| Value::str(&s)))
}
