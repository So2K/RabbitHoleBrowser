//! CSS Transforms in the CSSOM: validation and canonical serialization of
//! the specified values of the transform properties (`transform`,
//! `translate`, `rotate`, `scale`, the origins, `perspective`, ...).

use super::{css_wide, tokens_to_css};
use rabbithole_css::Token;
use rabbithole_style::color_calc::fmt_number;
use rabbithole_style::specified_math::specified as math_specified;
use rabbithole_style::values::{self, LengthValue};

pub(super) fn handles(name: &str) -> bool {
    matches!(name, "-webkit-transform" | "-webkit-perspective" | "transform" | "translate" | "rotate" | "scale" | "transform-origin" | "perspective-origin" | "perspective" | "transform-box" | "backface-visibility")
}

fn substituted(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| matches!(t, Token::Function(f) if ["var", "env", "attr", "if", "random"].iter().any(|n| f.eq_ignore_ascii_case(n)) || f.starts_with("--")))
}

/// A parsed component: its canonical text and what it is.
#[derive(Clone)]
#[allow(dead_code)]
struct Val {
    text: String,
    /// A literal zero (`0`, `0px`, `0deg`).
    zero: bool,
    percent: bool,
    /// A math function (kept as simplified).
    calc: bool,
    /// The number of a literal number / percentage.
    num: Option<f64>,
}

fn math_val(proxy: &str, c: &[Token]) -> Option<Val> {
    let text = math_specified(proxy, c, &tokens_to_css)??;
    Some(Val { text, zero: false, percent: false, calc: true, num: None })
}

fn is_function(c: &[Token]) -> bool {
    matches!(c.first(), Some(Token::Function(_)))
}

/// `<length-percentage>` (or `<length>` when `pct` is false).
fn length(c: &[Token], pct: bool) -> Option<Val> {
    if is_function(c) {
        let v = math_val(if pct { "width" } else { "perspective" }, c)?;
        return Some(v);
    }
    match c {
        [Token::Number(n, _)] if *n == 0.0 => Some(Val { text: "0px".into(), zero: true, percent: false, calc: false, num: None }),
        [Token::Percentage(_)] if pct => Some(Val { text: tokens_to_css(c), zero: false, percent: true, calc: false, num: None }),
        [Token::Dimension(v, u)] => {
            values::parse_length(c).filter(|l| !matches!(l, LengthValue::Percent(_)))?;
            Some(Val { text: tokens_to_css(c), zero: *v == 0.0 && u.eq_ignore_ascii_case("px"), percent: false, calc: false, num: None })
        }
        _ => None,
    }
}

fn angle(c: &[Token]) -> Option<Val> {
    if is_function(c) {
        return math_val("rotate", c);
    }
    match c {
        [Token::Number(n, _)] if *n == 0.0 => Some(Val { text: "0deg".into(), zero: true, percent: false, calc: false, num: None }),
        [Token::Dimension(v, u)] if matches!(u.to_ascii_lowercase().as_str(), "deg" | "grad" | "rad" | "turn") => {
            Some(Val { text: tokens_to_css(c), zero: *v == 0.0, percent: false, calc: false, num: Some(f64::from(*v)) })
        }
        _ => None,
    }
}

fn number(c: &[Token]) -> Option<Val> {
    if is_function(c) {
        return math_val("flex-grow", c);
    }
    match c {
        [Token::Number(n, _)] => Some(Val { text: tokens_to_css(c), zero: *n == 0.0, percent: false, calc: false, num: Some(f64::from(*n)) }),
        _ => None,
    }
}

/// `<number> | <percentage>`: a percentage is written as the number.
fn number_pct(c: &[Token]) -> Option<Val> {
    if is_function(c) {
        return math_val("scale", c);
    }
    match c {
        [Token::Number(n, _)] => Some(Val { text: tokens_to_css(c), zero: false, percent: false, calc: false, num: Some(f64::from(*n)) }),
        [Token::Percentage(p)] => {
            let v = f64::from(*p) / 100.0;
            Some(Val { text: fmt_number(v), zero: false, percent: false, calc: false, num: Some(v) })
        }
        _ => None,
    }
}

fn keyword(parts: &[&[Token]], allowed: &[&str]) -> Option<String> {
    let [c] = parts else { return None };
    values::ident(c).filter(|k| allowed.contains(&k.as_str()))
}

pub(super) fn specified(name: &str, tokens: &[Token]) -> Option<String> {
    let parts = values::components(tokens);
    if let [c] = parts.as_slice() {
        if let Some(k) = values::ident(c).filter(|k| css_wide(k)) {
            return Some(k);
        }
    }
    if substituted(tokens) {
        return Some(tokens_to_css(tokens));
    }
    let webkit = name.starts_with("-webkit-");
    match name {
        "transform-box" => keyword(&parts, &["content-box", "border-box", "fill-box", "stroke-box", "view-box"]),
        "backface-visibility" => keyword(&parts, &["visible", "hidden"]),
        "perspective" | "-webkit-perspective" => {
            let [c] = parts.as_slice() else { return None };
            if values::is_ident(c, "none") {
                return Some("none".into());
            }
            // (`-webkit-perspective: <number>` is in px.)
            if let (true, [Token::Number(n, _)]) = (webkit, c) {
                return (*n >= 0.0).then(|| format!("{}px", fmt_number(f64::from(*n))));
            }
            let v = length(c, false)?;
            if matches!(c, [Token::Dimension(n, _)] if *n < 0.0) {
                return None;
            }
            Some(v.text)
        }
        "transform-origin" | "perspective-origin" => origin(name == "transform-origin", &parts),
        "translate" => translate(&parts),
        "rotate" => rotate(&parts),
        "scale" => scale(&parts),
        _ => transform(&parts, webkit),
    }
}

fn translate(parts: &[&[Token]]) -> Option<String> {
    if let [c] = parts {
        if values::is_ident(c, "none") {
            return Some("none".into());
        }
    }
    let x = length(parts.first()?, true)?;
    let y = match parts.get(1) {
        Some(c) => Some(length(c, true)?),
        None => None,
    };
    let z = match parts.get(2) {
        Some(c) => Some(length(c, false)?),
        None => None,
    };
    if parts.len() > 3 {
        return None;
    }
    let z = z.filter(|z| !z.zero);
    let y = y.filter(|y| !(y.zero && z.is_none()));
    let mut out = vec![x.text];
    if let Some(y) = &y {
        out.push(y.text.clone());
    } else if z.is_some() {
        out.push("0px".into());
    }
    if let Some(z) = z {
        out.push(z.text);
    }
    Some(out.join(" "))
}

fn scale(parts: &[&[Token]]) -> Option<String> {
    if let [c] = parts {
        if values::is_ident(c, "none") {
            return Some("none".into());
        }
    }
    if parts.is_empty() || parts.len() > 3 {
        return None;
    }
    let mut v: Vec<Val> = parts.iter().map(|c| number_pct(c)).collect::<Option<_>>()?;
    if v.len() == 3 && v[2].num == Some(1.0) {
        v.pop();
    }
    if v.len() == 2 && v[0].num.is_some() && v[0].num == v[1].num {
        v.pop();
    }
    Some(v.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" "))
}

fn negate_angle(c: &[Token]) -> Option<String> {
    match c {
        [Token::Number(..)] => Some("0deg".into()),
        [Token::Dimension(v, u)] => Some(format!("{}{u}", fmt_number(-f64::from(*v)))),
        _ => None,
    }
}

fn rotate(parts: &[&[Token]]) -> Option<String> {
    if let [c] = parts {
        if values::is_ident(c, "none") {
            return Some("none".into());
        }
    }
    let mut kinds = String::new();
    let mut ang: Option<(&[Token], Val)> = None;
    let mut axis: Option<(f64, f64, f64)> = None;
    let mut nums: Vec<Val> = Vec::new();
    for c in parts {
        if let Some(k) = values::ident(c) {
            axis = Some(match k.as_str() {
                "x" => (1.0, 0.0, 0.0),
                "y" => (0.0, 1.0, 0.0),
                "z" => (0.0, 0.0, 1.0),
                _ => return None,
            });
            kinds.push('I');
        } else if !matches!(c, [Token::Number(..)]) && angle(c).is_some() {
            let a = angle(c)?;
            if ang.is_some() {
                return None;
            }
            ang = Some((c, a));
            kinds.push('A');
        } else if let Some(n) = number(c) {
            nums.push(n);
            kinds.push('N');
        } else {
            return None;
        }
    }
    // A lone unitless zero is the angle 0.
    if ang.is_none() && kinds == "N" && nums[0].zero {
        return Some("0deg".into());
    }
    let (ac, a) = ang?;
    match kinds.as_str() {
        "A" | "IA" | "AI" => {}
        "NNNA" | "ANNN" => {
            let lits: Option<Vec<f64>> = nums.iter().map(|n| n.num).collect();
            match lits {
                Some(l) => axis = Some((l[0], l[1], l[2])),
                None => {
                    let ns: Vec<&str> = nums.iter().map(|n| n.text.as_str()).collect();
                    return Some(format!("{} {}", ns.join(" "), a.text));
                }
            }
        }
        _ => return None,
    }
    let (x, y, z) = axis.unwrap_or((0.0, 0.0, 1.0));
    let one = |sign: f64| -> Option<String> { if sign > 0.0 { Some(a.text.clone()) } else { negate_angle(ac) } };
    let prefixed = |prefix: &str, sign: f64| one(sign).map(|t| if prefix.is_empty() { t } else { format!("{prefix} {t}") });
    let out = if x == 0.0 && y == 0.0 && z != 0.0 {
        prefixed("", z)
    } else if y == 0.0 && z == 0.0 && x != 0.0 {
        prefixed("x", x)
    } else if x == 0.0 && z == 0.0 && y != 0.0 {
        prefixed("y", y)
    } else {
        None
    };
    Some(out.unwrap_or_else(|| format!("{} {} {} {}", fmt_number(x), fmt_number(y), fmt_number(z), a.text)))
}

#[derive(Clone, Copy, PartialEq)]
enum Kw {
    H,
    V,
    C,
}

fn origin(transform: bool, parts: &[&[Token]]) -> Option<String> {
    enum P {
        K(&'static str, Kw),
        L(Val),
    }
    let item = |c: &[Token]| -> Option<P> {
        if let Some(k) = values::ident(c) {
            return Some(match k.as_str() {
                "left" => P::K("left", Kw::H),
                "right" => P::K("right", Kw::H),
                "top" => P::K("top", Kw::V),
                "bottom" => P::K("bottom", Kw::V),
                "center" => P::K("center", Kw::C),
                _ => return None,
            });
        }
        length(c, true).map(P::L)
    };
    let items: Vec<P> = parts.iter().map(|c| item(c)).collect::<Option<_>>()?;
    let text = |p: &P| match p {
        P::K(k, _) => (*k).to_string(),
        P::L(v) => v.text.clone(),
    };
    let center = || P::K("center", Kw::C);
    // `x y` in canonical order from one or two components.
    let pair = |a: &P, b: &P| -> Option<(String, String)> {
        let kind = |p: &P| match p {
            P::K(_, k) => Some(*k),
            P::L(_) => None,
        };
        if kind(a) == Some(Kw::V) {
            // `top center`, `bottom left`: swapped.
            return match kind(b) {
                Some(Kw::H | Kw::C) => Some((text(b), text(a))),
                _ => None,
            };
        }
        if kind(b) == Some(Kw::H) {
            return if kind(a) == Some(Kw::C) { Some((text(b), text(a))) } else { None };
        }
        Some((text(a), text(b)))
    };
    let (n, z) = match items.len() {
        1 | 2 => (items.len(), None),
        3 if transform => {
            let z = length(parts[2], false)?;
            (2, Some(z.text))
        }
        4 if !transform => (4, None),
        _ => return None,
    };
    let (x, y) = match n {
        1 => match &items[0] {
            P::K(_, Kw::V) => (text(&center()), text(&items[0])),
            other => (text(other), text(&center())),
        },
        2 => pair(&items[0], &items[1])?,
        _ => {
            // `[left | right] <lp> && [top | bottom] <lp>` in either order.
            let edge = |k: &P, v: &P| -> Option<(Kw, String)> {
                match (k, v) {
                    (P::K(name, kw @ (Kw::H | Kw::V)), P::L(l)) => Some((*kw, format!("{name} {}", l.text))),
                    _ => None,
                }
            };
            let (a, b) = (edge(&items[0], &items[1])?, edge(&items[2], &items[3])?);
            match (a.0, b.0) {
                (Kw::H, Kw::V) => (a.1, b.1),
                (Kw::V, Kw::H) => (b.1, a.1),
                _ => return None,
            }
        }
    };
    Some(match z {
        Some(z) => format!("{x} {y} {z}"),
        None => format!("{x} {y}"),
    })
}

fn transform(parts: &[&[Token]], webkit: bool) -> Option<String> {
    if let [c] = parts {
        if values::is_ident(c, "none") {
            return Some("none".into());
        }
    }
    if parts.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    for c in parts {
        let [Token::Function(name), inner @ .., Token::CloseParen] = c else { return None };
        let comps = values::components(inner);
        let groups = values::split_commas(&comps);
        let args: Vec<&[Token]> = groups.iter().map(|g| match g.as_slice() {
            [c] => Some(*c),
            _ => None,
        }).collect::<Option<_>>()?;
        let lower = name.to_ascii_lowercase();
        let n = args.len();
        let all = |f: &dyn Fn(&[Token]) -> Option<Val>| -> Option<Vec<Val>> { args.iter().map(|a| f(a)).collect() };
        let lp = |c: &[Token]| length(c, true);
        let len = |c: &[Token]| length(c, false);
        let vals: Vec<Val> = match (lower.as_str(), n) {
            ("translate", 1 | 2) | ("translatex" | "translatey", 1) => all(&lp)?,
            ("translatez", 1) => all(&len)?,
            ("translate3d", 3) => vec![lp(args[0])?, lp(args[1])?, len(args[2])?],
            ("scale", 1 | 2) | ("scalex" | "scaley" | "scalez", 1) | ("scale3d", 3) => all(&number_pct)?,
            ("rotate" | "rotatex" | "rotatey" | "rotatez", 1) | ("skewx" | "skewy", 1) | ("skew", 1 | 2) => all(&angle)?,
            ("rotate3d", 4) => vec![number(args[0])?, number(args[1])?, number(args[2])?, angle(args[3])?],
            ("matrix", 6) | ("matrix3d", 16) => all(&number)?,
            ("perspective", 1) => {
                if values::is_ident(args[0], "none") {
                    vec![Val { text: "none".into(), zero: false, percent: false, calc: false, num: None }]
                } else {
                    if matches!(args[0], [Token::Dimension(v, _)] if *v < 0.0) {
                        return None;
                    }
                    match (webkit, args[0]) {
                        (true, [Token::Number(n, _)]) if *n >= 0.0 => vec![Val { text: format!("{}px", fmt_number(f64::from(*n))), zero: false, percent: false, calc: false, num: None }],
                        _ => vec![len(args[0])?],
                    }
                }
            }
            _ => return None,
        };
        let mut vals = vals;
        // `skew(a, 0)` is `skew(a)`.
        if lower == "skew" && vals.len() == 2 && vals[1].zero {
            vals.pop();
        }
        let shown = if matches!(lower.as_str(), "scalex" | "scaley" | "scalez" | "skewx" | "skewy") { lower.clone() } else { name.clone() };
        out.push(format!("{shown}({})", vals.iter().map(|v| v.text.as_str()).collect::<Vec<_>>().join(", ")));
    }
    Some(out.join(" "))
}

/// Only commitStyles needs to distinguish an axis-specific function from
/// the equivalent primitive. Recover it from the surrounding keyframes,
/// keeping the layout transform representation independent of spelling.
fn common_functions(effect: &crate::webanim::WebAnimEffect) -> Option<Vec<String>> {
    let progress = effect.progress?;
    let frames: Vec<_> = effect.frames.iter().filter_map(|frame| {
        let (_, text) = frame.decls.iter().rev().find(|(name, _)| name == "transform")?;
        Some((frame.offset, text))
    }).collect();
    if frames.len() < 2 { return None; }
    let right = frames.partition_point(|(offset, _)| *offset <= progress).clamp(1, frames.len() - 1);
    let functions = |text: &str| {
        let tokens = rabbithole_css::Tokenizer::tokenize(text);
        values::components(&tokens).iter().map(|p| match p {
            [Token::Function(f), ..] => Some(f.to_ascii_lowercase()),
            _ => None,
        }).collect::<Option<Vec<_>>>()
    };
    let from = functions(frames[right - 1].1)?;
    let to = functions(frames[right].1)?;
    Some(from.into_iter().zip(to).map(|(a, b)| if a == b { a } else { String::new() }).collect())
}

/// CSS Transforms 1 §2: a computed transform is still a function list.
/// Each matrix has unitless px translations, so undo zoom on each
/// function separately. getComputedStyle resolves a single matrix instead.
pub(crate) fn computed(s: &rabbithole_style::ComputedStyle, effect: Option<&crate::webanim::WebAnimEffect>) -> String {
    if s.transform.is_empty() { return "none".into(); }
    let names = effect.and_then(common_functions).unwrap_or_default();
    transform_functions(&s.transform, &names, s.effective_zoom)
}

/// Serialize a computed list without resolving percentages against a box.
pub fn transform_functions(ops: &[rabbithole_style::TransformOp], names: &[String], zoom: f32) -> String {
    use rabbithole_style::{Length, TransformOp::*};
    use super::{effects::degrees, mnum, position_css, unzoom_css};
    let number_list = |m: &[f32]| m.iter().map(|x| mnum(*x)).collect::<Vec<_>>().join(", ");
    let length = |l: &Length| match l {
        Length::Calc(v, p) if *p == 0.0 => format!("{}px", mnum(*v)),
        Length::Calc(v, p) if *v == 0.0 => format!("{}%", mnum(*p)),
        Length::Px(v) => format!("{}px", mnum(*v)),
        _ => position_css(l),
    };
    ops.iter().enumerate().map(|(i, op)| {
        let hint = names.get(i).map_or("", String::as_str);
        let text = match op {
            Translate(x, y) => {
                let (x, y) = (length(x), length(y));
                if hint == "translatex" && y == "0px" { format!("translateX({x})") }
                else if hint == "translatey" && x == "0px" { format!("translateY({y})") }
                else if y == "0px" { format!("translate({x})") }
                else { format!("translate({x}, {y})") }
            }
            Translate3d(x, y, z) => {
                let (x, y, z) = (length(x), length(y), mnum(*z));
                if hint == "translatez" && x == "0px" && y == "0px" { format!("translateZ({z}px)") }
                else { format!("translate3d({x}, {y}, {z}px)") }
            }
            Scale(x, y) if hint == "scalex" && *y == 1.0 => format!("scaleX({})", mnum(*x)),
            Scale(x, y) if hint == "scaley" && *x == 1.0 => format!("scaleY({})", mnum(*y)),
            Scale(x, y) if x == y => format!("scale({})", mnum(*x)),
            Scale(x, y) => format!("scale({}, {})", mnum(*x), mnum(*y)),
            Scale3d(x, y, z) if hint == "scalez" && *x == 1.0 && *y == 1.0 => format!("scaleZ({})", mnum(*z)),
            Scale3d(x, y, z) => format!("scale3d({}, {}, {})", mnum(*x), mnum(*y), mnum(*z)),
            Rotate(a) => format!("rotate({})", degrees(*a)),
            Rotate3d(x, y, z, a) => {
                let a = degrees(*a);
                match (hint, *x, *y, *z) {
                    ("rotatex", 1.0, 0.0, 0.0) => format!("rotateX({a})"),
                    ("rotatey", 0.0, 1.0, 0.0) => format!("rotateY({a})"),
                    ("rotatez", 0.0, 0.0, 1.0) => format!("rotateZ({a})"),
                    _ => format!("rotate3d({}, {}, {}, {a})", mnum(*x), mnum(*y), mnum(*z)),
                }
            }
            Skew(x, y) if *y == 0.0 => format!("skew({})", degrees(*x)),
            Skew(x, y) => format!("skew({}, {})", degrees(*x), degrees(*y)),
            SkewX(a) => format!("skewX({})", degrees(*a)),
            SkewY(a) => format!("skewY({})", degrees(*a)),
            Perspective(None) => "perspective(none)".into(),
            Perspective(Some(d)) => format!("perspective({}px)", mnum(*d)),
            Matrix(m) => format!("matrix({})", number_list(m)),
            Matrix3d(m) => format!("matrix3d({})", number_list(&**m)),
        };
        unzoom_css(&text, zoom)
    }).collect::<Vec<_>>().join(" ")
}
