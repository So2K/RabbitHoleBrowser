//! Permissions Policy: the `Permissions-Policy` response header and the
//! `allow` attribute of frames, evaluated for one feature.

use std::collections::HashMap;

#[derive(Debug, PartialEq)]
pub(crate) enum Item {
    Star,
    SelfOrigin,
    Src,
    Origin(String),
}

/// Split at `sep` outside parentheses and double quotes.
fn split_top(text: &str, sep: char) -> Vec<&str> {
    let (mut out, mut depth, mut quoted, mut start) = (Vec::new(), 0i32, false, 0usize);
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => depth -= 1,
            c if c == sep && !quoted && depth == 0 => {
                out.push(&text[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&text[start..]);
    out
}

fn item(token: &str) -> Option<Item> {
    let t = token.trim();
    Some(match t {
        "*" => Item::Star,
        "self" | "'self'" => Item::SelfOrigin,
        "src" | "'src'" => Item::Src,
        "'none'" | "none" => return None,
        _ => Item::Origin(t.trim_matches('"').trim_end_matches('/').to_ascii_lowercase()),
    })
}

/// The header's dictionary: feature -> allowlist (empty: `()`, nobody).
pub(crate) fn parse_header(header: &str) -> HashMap<String, Vec<Item>> {
    let mut out = HashMap::new();
    for member in split_top(header, ',') {
        let Some((name, value)) = member.split_once('=') else { continue };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        let inner = value.strip_prefix('(').and_then(|v| v.split_once(')')).map(|(v, _)| v).unwrap_or(value);
        let items = inner.split_ascii_whitespace().filter_map(item).collect();
        out.insert(name, items);
    }
    out
}

/// Does the document's own header enable `feature` for `origin`?
pub(crate) fn header_allows(header: Option<&str>, feature: &str, origin: &str, document_origin: &str, default_self: bool) -> bool {
    match header.map(parse_header).and_then(|mut m| m.remove(feature)) {
        None => !default_self || origin == document_origin,
        Some(items) => items.iter().any(|i| match i {
            Item::Star => true,
            Item::SelfOrigin => origin == document_origin,
            Item::Src => false,
            Item::Origin(o) => o == origin,
        }),
    }
}

/// Does the frame's `allow` attribute enable `feature` for the document in
/// it (`child_origin`) embedded by a document of `parent_origin`?
pub(crate) fn container_allows(allow: Option<&str>, feature: &str, parent_origin: &str, child_origin: &str, default_self: bool) -> bool {
    let directive = allow.and_then(|a| {
        a.split(';').map(str::trim).find(|d| d.split_ascii_whitespace().next().is_some_and(|n| n.eq_ignore_ascii_case(feature)))
    });
    let Some(directive) = directive else { return !default_self || child_origin == parent_origin };
    let values: Vec<&str> = directive.split_ascii_whitespace().skip(1).collect();
    values.is_empty() || values.iter().any(|v| match item(v) {
        Some(Item::Star) | Some(Item::Src) => true,
        Some(Item::SelfOrigin) => child_origin == parent_origin,
        Some(Item::Origin(o)) => o == child_origin.to_ascii_lowercase(),
        None => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_and_allow_attribute() {
        let h = Some("camera=(), geolocation=(self \"https://a.test\"), web-share=*");
        assert!(!header_allows(h, "camera", "https://x.test", "https://x.test", true));
        assert!(header_allows(h, "geolocation", "https://a.test", "https://x.test", true));
        assert!(header_allows(h, "geolocation", "https://x.test", "https://x.test", true));
        assert!(!header_allows(h, "geolocation", "https://b.test", "https://x.test", true));
        assert!(header_allows(h, "web-share", "https://b.test", "https://x.test", true));
        // Undeclared: the default allowlist.
        assert!(header_allows(None, "camera", "https://x.test", "https://x.test", true));
        assert!(!header_allows(None, "camera", "https://y.test", "https://x.test", true));
        assert!(header_allows(None, "sync-xhr", "https://y.test", "https://x.test", false));
        let allow = Some("camera 'self'; microphone *; web-share https://c.test; geolocation 'none'; fullscreen");
        assert!(container_allows(allow, "camera", "https://p.test", "https://p.test", true));
        assert!(!container_allows(allow, "camera", "https://p.test", "https://c.test", true));
        assert!(container_allows(allow, "microphone", "https://p.test", "https://c.test", true));
        assert!(container_allows(allow, "web-share", "https://p.test", "https://c.test", true));
        assert!(!container_allows(allow, "geolocation", "https://p.test", "https://p.test", true));
        assert!(container_allows(allow, "fullscreen", "https://p.test", "https://c.test", true));
        assert!(!container_allows(None, "camera", "https://p.test", "https://c.test", true));
        assert!(container_allows(None, "camera", "https://p.test", "https://p.test", true));
    }
}
