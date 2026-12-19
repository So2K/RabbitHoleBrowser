//! Generated content: `content`, counters and `quotes`.

use super::ApplyCtx;
use crate::computed::*;
use crate::values;
use rabbithole_css::Token;

/// The counter style argument of `counter()` / `counters()`: a name or
/// `symbols()`.
fn counter_style_arg(arg: Option<&Vec<&[Token]>>) -> Option<CounterStyleRef> {
    let Some(arg) = arg else { return Some(CounterStyleRef::Type(ListStyleType::Decimal)) };
    let [c] = arg.as_slice() else { return None };
    match c {
        [Token::Ident(k)] => {
            if ["inherit", "initial", "unset", "revert", "revert-layer", "default"].iter().any(|w| k.eq_ignore_ascii_case(w)) {
                return None;
            }
            Some(match crate::cascade::list_style_type(k) {
                Some(t) => CounterStyleRef::Type(t),
                None => CounterStyleRef::Named(k.clone()),
            })
        }
        _ => parse_symbols(c).map(|(system, syms)| CounterStyleRef::Symbols(system, syms)),
        _ => None,
    }
}

fn parse_content(comps: &[&[Token]], ctx: &ApplyCtx) -> Option<Content> {
    if comps.len() == 1 {
        if values::is_ident(comps[0], "normal") {
            return Some(Content::Normal);
        }
        if values::is_ident(comps[0], "none") {
            return Some(Content::None);
        }
    }
    let mut items = Vec::new();
    for c in comps {
        match c {
            [Token::String(s)] => items.push(ContentItem::String(s.clone())),
            [Token::Ident(i)] => match i.to_ascii_lowercase().as_str() {
                "open-quote" => items.push(ContentItem::OpenQuote),
                "close-quote" => items.push(ContentItem::CloseQuote),
                "no-open-quote" => items.push(ContentItem::NoOpenQuote),
                "no-close-quote" => items.push(ContentItem::NoCloseQuote),
                "normal" | "none" => return None,
                _ => return None,
            },
            [Token::Url(u)] => items.push(ContentItem::Url(ctx.url(u))),
            _ => {
                let name = super::fn_name(c)?;
                let args = super::fn_args(c);
                match name.as_str() {
                    "url" => {
                        let u = crate::cascade::url_of(c)?;
                        items.push(ContentItem::Url(ctx.url(&u)));
                    }
                    "attr" => {
                        let a = args.first()?.first()?;
                        let n = match a {
                            [Token::Ident(n)] | [Token::String(n)] => n.to_ascii_lowercase(),
                            _ => return None,
                        };
                        items.push(ContentItem::Attr(n));
                    }
                    "counter" => {
                        if args.is_empty() || args.len() > 2 {
                            return None;
                        }
                        let n = match args[0].as_slice() {
                            [[Token::Ident(name)]] if counter_name(name) => name.clone(),
                            _ => return None,
                        };
                        let style = counter_style_arg(args.get(1))?;
                        items.push(ContentItem::Counter(n, style));
                    }
                    "counters" => {
                        if args.len() < 2 || args.len() > 3 {
                            return None;
                        }
                        let n = match args[0].as_slice() {
                            [[Token::Ident(name)]] if counter_name(name) => name.clone(),
                            _ => return None,
                        };
                        let sep = match args[1].as_slice() {
                            [[Token::String(s)]] => s.clone(),
                            _ => return None,
                        };
                        let style = counter_style_arg(args.get(2))?;
                        items.push(ContentItem::Counters(n, sep, style));
                    }
                    "image-set" | "-webkit-image-set" => match super::background::parse_image(c, rabbithole_gfx::Color::BLACK, ctx) {
                        Some(BackgroundImage::Url(u)) => items.push(ContentItem::Url(u)),
                        Some(BackgroundImage::ScaledUrl(u, r)) => items.push(ContentItem::ScaledUrl(u, r)),
                        Some(_) => {}
                        None => return None,
                    },
                    "linear-gradient" | "radial-gradient" | "var" => {}
                    _ => return None,
                }
            }
        }
    }
    Some(Content::Items(items))
}

/// Is the content list one image?
pub fn is_single_image(c: &Content) -> bool {
    matches!(c, Content::Items(items) if matches!(items.as_slice(), [ContentItem::Url(_) | ContentItem::ScaledUrl(..)]))
}

/// A valid counter name: any identifier except `none` and the CSS-wide
/// keywords (CSS Lists 3 §4.2).
fn counter_name(name: &str) -> bool {
    !["none", "inherit", "initial", "unset", "revert", "revert-layer", "default"].iter().any(|k| name.eq_ignore_ascii_case(k))
}

fn counter_integer(c: &[Token]) -> Option<i32> {
    match c {
        [Token::Number(n)] if n.fract() == 0.0 => Some(*n as i32),
        // A math function resolves to a number, rounded to an integer.
        [Token::Function(_), ..] => {
            let v = values::math(c, crate::color_calc::Ty::NUMBER)?;
            (!v.is_nan()).then(|| v.round().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32)
        }
        _ => None,
    }
}

/// `counter-reset`: `[<name> <integer>? | reversed(<name>) <integer>?]+ | none`.
fn parse_resets(comps: &[&[Token]]) -> Option<Vec<CounterReset>> {
    if comps.len() == 1 && values::is_ident(comps[0], "none") {
        return Some(Vec::new());
    }
    let mut out: Vec<CounterReset> = Vec::new();
    for c in comps {
        if let Some(n) = counter_integer(c) {
            out.last_mut().filter(|l| l.value.is_none())?.value = Some(n);
        } else if let [Token::Ident(name)] = c {
            if !counter_name(name) {
                return None;
            }
            out.push(CounterReset { name: name.clone(), value: None, reversed: false });
        } else if super::fn_name(c).as_deref() == Some("reversed") {
            let args = super::fn_args(c);
            let name = match args.as_slice() {
                [a] => match a.as_slice() {
                    [[Token::Ident(name)]] if counter_name(name) => name.clone(),
                    _ => return None,
                },
                _ => return None,
            };
            out.push(CounterReset { name, value: None, reversed: true });
        } else {
            return None;
        }
    }
    Some(out)
}

/// `counter-increment` / `counter-set`: `[<name> <integer>?]+ | none`.
fn parse_counters(comps: &[&[Token]], default: i32) -> Option<Vec<(String, i32)>> {
    if comps.len() == 1 && values::is_ident(comps[0], "none") {
        return Some(Vec::new());
    }
    let mut out: Vec<(String, i32)> = Vec::new();
    let mut open = false;
    for c in comps {
        if let Some(n) = counter_integer(c) {
            if !open {
                return None;
            }
            out.last_mut()?.1 = n;
            open = false;
        } else if let [Token::Ident(name)] = c {
            if !counter_name(name) {
                return None;
            }
            out.push((name.clone(), default));
            open = true;
        } else {
            return None;
        }
    }
    Some(out)
}

pub fn apply(name: &str, comps: &[&[Token]], style: &mut ComputedStyle, ctx: &ApplyCtx) -> bool {
    match name {
        "content" => {
            match parse_content(comps, ctx) {
                Some(c) if ctx.pseudo => style.content = c,
                // On an element, a single image replaces its contents
                // (CSS Content 3 §2); `normal` / `none` keep them.
                Some(c @ Content::Items(_)) if is_single_image(&c) => style.content = c,
                Some(Content::Normal | Content::None) => style.content = Content::Normal,
                _ => {}
            }
        }
        "counter-reset" => {
            if let Some(v) = parse_resets(comps) {
                style.counter_reset = v;
            }
        }
        "counter-set" => {
            if let Some(v) = parse_counters(comps, 0) {
                style.counter_set = v;
            }
        }
        "counter-increment" => {
            if let Some(v) = parse_counters(comps, 1) {
                style.counter_increment = v;
            }
        }
        "quotes" => {
            if comps.len() == 1 {
                if values::is_ident(comps[0], "none") {
                    style.quotes = Vec::new();
                    style.rare_mut().quotes = 1;
                    return true;
                }
                if values::is_ident(comps[0], "auto") {
                    style.quotes = vec![("\u{201C}".into(), "\u{201D}".into()), ("\u{2018}".into(), "\u{2019}".into())];
                    if style.rare.is_some() {
                        style.rare_mut().quotes = 0;
                    }
                    return true;
                }
                if values::is_ident(comps[0], "match-parent") {
                    style.rare_mut().quotes = 2;
                    return true;
                }
            }
            let strs: Vec<String> = comps
                .iter()
                .filter_map(|c| match c {
                    [Token::String(s)] => Some(s.clone()),
                    _ => None,
                })
                .collect();
            if strs.len() == comps.len() && strs.len() % 2 == 0 {
                style.quotes = strs.chunks(2).map(|p| (p[0].clone(), p[1].clone())).collect();
                style.rare_mut().quotes = 3;
            }
        }
        _ => return false,
    }
    true
}

/// `symbols(<system>? <symbol>+)`: the system and its symbols.
pub(crate) fn parse_symbols(c: &[Token]) -> Option<(String, Vec<String>)> {
    if super::fn_name(c).as_deref() != Some("symbols") {
        return None;
    }
    let comps = values::components(&c[1..c.len().saturating_sub(1)]);
    let (system, rest) = match comps.first().and_then(|f| values::ident(f)) {
        Some(k) if ["cyclic", "numeric", "alphabetic", "symbolic", "fixed"].contains(&k.as_str()) => (k, &comps[1..]),
        _ => ("symbolic".to_string(), &comps[..]),
    };
    let syms: Option<Vec<String>> = rest.iter().map(|c| match c {
        [Token::String(s)] => Some(s.clone()),
        _ => None,
    }).collect();
    let syms = syms?;
    let min = if matches!(system.as_str(), "alphabetic" | "numeric") { 2 } else { 1 };
    (syms.len() >= min).then_some((system, syms))
}
