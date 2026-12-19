//! CSSOM serialization of the text decoration properties (CSS Text
//! Decoration 3 and 4): validity and canonical order of the specified
//! values.
use super::{css_wide, specified_color, tokens_to_css};
use rabbithole_css::Token;
use rabbithole_style::values::{components, ident};

const LENGTH_UNITS: [&str; 26] = [
    "px", "cm", "mm", "q", "in", "pc", "pt", "em", "rem", "ex", "rex", "ch", "rch", "cap", "rcap", "ic", "ric", "lh", "rlh",
    "vw", "vh", "vmin", "vmax", "vi", "vb", "svw",
];

pub(super) fn handles(name: &str) -> bool {
    matches!(
        name,
        "text-decoration-line" | "text-decoration-style" | "text-decoration-skip-ink" | "text-decoration-skip-spaces"
            | "text-underline-position" | "text-emphasis-position" | "text-decoration-thickness" | "text-underline-offset"
            | "text-decoration" | "text-decoration-inset" | "text-shadow"
    )
}

pub(super) fn deferred(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| matches!(t, Token::Function(f) if ["var", "env", "attr", "if"].iter().any(|n| f.eq_ignore_ascii_case(n)) || f.starts_with("--")))
}

fn is_length_unit(u: &str) -> bool {
    let u = u.to_ascii_lowercase();
    LENGTH_UNITS.contains(&u.as_str()) || matches!(u.as_str(), "dvw" | "dvh" | "lvw" | "lvh" | "svh" | "cqw" | "cqh" | "cqi" | "cqb" | "cqmin" | "cqmax" | "dvi" | "dvb" | "svi" | "svb" | "lvi" | "lvb" | "dvmin" | "dvmax" | "svmin" | "svmax" | "lvmin" | "lvmax")
}

/// A `<length-percentage>` component in its specified form.
pub(super) fn length_percentage(name: &str, c: &[Token]) -> Option<String> {
    match rabbithole_style::specified_math::specified(name, c, &tokens_to_css) {
        Some(Some(v)) => return Some(v),
        Some(None) => return None,
        None => {}
    }
    match c {
        [Token::Number(n, _)] if *n == 0.0 => Some("0px".into()),
        [Token::Dimension(_, u)] if is_length_unit(u) => Some(tokens_to_css(c)),
        [Token::Percentage(_)] => Some(tokens_to_css(c)),
        _ => None,
    }
}

/// `[ underline || overline || line-through || blink ]`, canonical order
/// (each keyword once).
fn line_keywords(parts: &[&[Token]]) -> Option<Vec<&'static str>> {
    let mut seen = [false; 4];
    for c in parts {
        let i = ["underline", "overline", "line-through", "blink"].iter().position(|k| ident(c).as_deref().is_some_and(|w| w.eq_ignore_ascii_case(k)))?;
        if seen[i] {
            return None;
        }
        seen[i] = true;
    }
    if parts.is_empty() {
        return None;
    }
    Some(["underline", "overline", "line-through", "blink"].into_iter().zip(seen).filter(|(_, s)| *s).map(|(k, _)| k).collect())
}

fn line(parts: &[&[Token]]) -> Option<String> {
    if let [c] = parts {
        if let Some(k) = ident(c).map(|k| k.to_ascii_lowercase()) {
            if matches!(k.as_str(), "none" | "spelling-error" | "grammar-error") {
                return Some(k);
            }
        }
    }
    line_keywords(parts).map(|k| k.join(" "))
}

fn decoration_style(c: &[Token]) -> Option<String> {
    let k = ident(c)?.to_ascii_lowercase();
    matches!(k.as_str(), "solid" | "double" | "dotted" | "dashed" | "wavy").then_some(k)
}

/// The specified value of a text decoration property: `None` when `name`
/// is not one, `Some(None)` when `tokens` are invalid, else its canonical
/// serialization.
pub(super) fn specified(name: &str, tokens: &[Token]) -> Option<Option<String>> {
    if !handles(name) || deferred(tokens) {
        return None;
    }
    let parts = components(tokens);
    if let [c] = parts.as_slice() {
        if let Some(k) = ident(c).filter(|k| css_wide(&k.to_ascii_lowercase())) {
            return Some(Some(k.to_ascii_lowercase()));
        }
    }
    let kw = |c: &[Token]| ident(c).map(|k| k.to_ascii_lowercase());
    Some(match name {
        "text-decoration-line" => line(&parts),
        "text-decoration-style" => match parts.as_slice() {
            [c] => decoration_style(c),
            _ => None,
        },
        "text-decoration-skip-ink" => match parts.as_slice() {
            [c] => kw(c).filter(|k| matches!(k.as_str(), "auto" | "none" | "all")),
            _ => None,
        },
        "text-decoration-skip-spaces" => match parts.as_slice() {
            [c] => kw(c).filter(|k| matches!(k.as_str(), "none" | "all" | "start" | "end")),
            [a, b] => match (kw(a).as_deref(), kw(b).as_deref()) {
                (Some("start"), Some("end")) | (Some("end"), Some("start")) => Some("start end".into()),
                _ => None,
            },
            _ => None,
        },
        "text-underline-position" => {
            let words: Option<Vec<String>> = parts.iter().map(|c| kw(c)).collect();
            words.and_then(|w| match w.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                ["auto"] => Some("auto".to_string()),
                list if !list.is_empty() && list.len() <= 2 => {
                    let side = list.iter().filter(|k| matches!(**k, "left" | "right")).count();
                    let pos = list.iter().filter(|k| matches!(**k, "under" | "from-font")).count();
                    if side + pos != list.len() || side > 1 || pos > 1 {
                        return None;
                    }
                    let mut out: Vec<&str> = list.iter().copied().filter(|k| matches!(*k, "under" | "from-font")).collect();
                    out.extend(list.iter().copied().filter(|k| matches!(*k, "left" | "right")));
                    Some(out.join(" "))
                }
                _ => None,
            })
        }
        "text-emphasis-position" => {
            let words: Option<Vec<String>> = parts.iter().map(|c| kw(c)).collect();
            words.and_then(|w| match w.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
                ["auto"] => Some("auto".to_string()),
                list if !list.is_empty() && list.len() <= 2 => {
                    let side = list.iter().filter(|k| matches!(**k, "left" | "right")).count();
                    let pos = list.iter().filter(|k| matches!(**k, "over" | "under")).count();
                    if side + pos != list.len() || side > 1 || pos != 1 {
                        return None;
                    }
                    let mut out = vec![*list.iter().find(|k| matches!(**k, "over" | "under"))?];
                    if list.contains(&"left") {
                        out.push("left");
                    }
                    Some(out.join(" "))
                }
                _ => None,
            })
        }
        "text-decoration-thickness" => match parts.as_slice() {
            [c] => match kw(c).as_deref() {
                Some("auto") => Some("auto".into()),
                Some("from-font") => Some("from-font".into()),
                Some(_) => None,
                None => length_percentage(name, c),
            },
            _ => None,
        },
        "text-underline-offset" => match parts.as_slice() {
            [c] => match kw(c).as_deref() {
                Some("auto") => Some("auto".into()),
                Some(_) => None,
                None => length_percentage(name, c),
            },
            _ => None,
        },
        "text-decoration-inset" => match parts.as_slice() {
            [c] if kw(c).as_deref() == Some("auto") => Some("auto".into()),
            [a] => length_percentage("text-underline-offset", a),
            [a, b] => length_percentage("text-underline-offset", a)
                .zip(length_percentage("text-underline-offset", b))
                .map(|(a, b)| if a == b { a } else { format!("{a} {b}") }),
            _ => None,
        },
        "text-shadow" => text_shadow(&parts),
        _ => shorthand(&parts),
    })
}

/// `text-decoration`: `<line> || <style> || <color> || <thickness>`,
/// serialized without the initial parts.
fn shorthand(parts: &[&[Token]]) -> Option<String> {
    let (mut lines, mut style, mut color, mut thickness): (Vec<&[Token]>, Option<String>, Option<String>, Option<String>) = (Vec::new(), None, None, None);
    let mut lines_done = false;
    for c in parts {
        let k = ident(c).map(|k| k.to_ascii_lowercase());
        if k.as_deref().is_some_and(|k| matches!(k, "underline" | "overline" | "line-through" | "blink" | "none" | "spelling-error" | "grammar-error")) {
            if lines_done {
                return None;
            }
            lines.push(c);
            continue;
        }
        if !lines.is_empty() {
            lines_done = true;
        }
        if let Some(s) = decoration_style(c) {
            if style.replace(s).is_some() {
                return None;
            }
        } else if matches!(k.as_deref(), Some("auto" | "from-font")) || length_percentage("text-decoration-thickness", c).is_some() {
            let v = k.clone().or_else(|| length_percentage("text-decoration-thickness", c))?;
            if thickness.replace(v).is_some() {
                return None;
            }
        } else if let Some(col) = specified_color("text-decoration-color", c) {
            if color.replace(col).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    let mut out: Vec<String> = Vec::new();
    if !lines.is_empty() {
        let l = line(&lines)?;
        if l != "none" {
            out.push(l);
        }
    }
    out.extend(style.filter(|s| s != "solid"));
    out.extend(thickness.filter(|t| t != "auto"));
    out.extend(color.filter(|c| !c.eq_ignore_ascii_case("currentcolor")));
    Some(if out.is_empty() { "none".into() } else { out.join(" ") })
}

/// `none | [ <color>? && <length>{2,3} ]#` (a blur is not negative).
fn text_shadow(parts: &[&[Token]]) -> Option<String> {
    if let [c] = parts {
        if ident(c).is_some_and(|k| k.eq_ignore_ascii_case("none")) {
            return Some("none".into());
        }
    }
    let mut out = Vec::new();
    for item in rabbithole_style::values::split_commas(parts) {
        let (mut color, mut lengths): (Option<String>, Vec<String>) = (None, Vec::new());
        for c in &item {
            if matches!(c, [Token::Percentage(_)]) {
                return None;
            }
            if let Some(l) = length_percentage("text-underline-offset", c) {
                if lengths.len() == 2 && matches!(c, [Token::Dimension(v, _)] if *v < 0.0) {
                    return None;
                }
                lengths.push(l);
            } else if let Some(col) = specified_color("text-decoration-color", c) {
                if color.replace(col).is_some() {
                    return None;
                }
            } else {
                return None;
            }
        }
        if !(2..=3).contains(&lengths.len()) {
            return None;
        }
        let mut text = Vec::new();
        text.extend(color);
        text.extend(lengths);
        out.push(text.join(" "));
    }
    (!out.is_empty()).then(|| out.join(", "))
}

#[cfg(test)]
mod tests {
    use super::specified;

    fn spec(name: &str, value: &str) -> Option<String> {
        specified(name, &rabbithole_css::Tokenizer::tokenize(value)).expect("handled")
    }

    #[test]
    fn lines_use_the_canonical_order_and_reject_repeats() {
        assert_eq!(spec("text-decoration-line", "blink line-through underline").as_deref(), Some("underline line-through blink"));
        assert_eq!(spec("text-decoration-line", "none underline"), None);
        assert_eq!(spec("text-decoration-line", "underline underline"), None);
        assert_eq!(spec("text-decoration-line", "auto"), None);
    }

    #[test]
    fn positions_and_skips() {
        assert_eq!(spec("text-underline-position", "right under").as_deref(), Some("under right"));
        assert_eq!(spec("text-underline-position", "auto under"), None);
        assert_eq!(spec("text-emphasis-position", "right under").as_deref(), Some("under"));
        assert_eq!(spec("text-emphasis-position", "over left").as_deref(), Some("over left"));
        assert_eq!(spec("text-emphasis-position", "auto left"), None);
        assert_eq!(spec("text-decoration-skip-spaces", "end start").as_deref(), Some("start end"));
        assert_eq!(spec("text-decoration-skip-spaces", "none all"), None);
        assert_eq!(spec("text-decoration-skip-ink", "edges"), None);
    }

    #[test]
    fn lengths_and_shorthands() {
        assert_eq!(spec("text-decoration-thickness", "0").as_deref(), Some("0px"));
        assert_eq!(spec("text-decoration-thickness", "otto"), None);
        assert_eq!(spec("text-underline-offset", "from-font"), None);
        assert_eq!(spec("text-decoration-inset", "0 0").as_deref(), Some("0px"));
        assert_eq!(spec("text-decoration-inset", "0 auto"), None);
        assert_eq!(spec("text-decoration", "double overline underline").as_deref(), Some("underline overline double"));
        assert_eq!(spec("text-decoration", "red line-through green"), None);
        assert_eq!(spec("text-decoration", "solid").as_deref(), Some("none"));
        assert_eq!(spec("text-shadow", "10px 20px 30px lime").as_deref(), Some("lime 10px 20px 30px"));
        assert_eq!(spec("text-shadow", "10px 20px -30px"), None);
        assert_eq!(spec("text-shadow", "10px"), None);
    }
}
