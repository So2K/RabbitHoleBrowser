//! CSS Animations 2 triggers: `timeline-trigger` (and its name, source,
//! activation-range and active-range longhands), `animation-trigger` and
//! `trigger-scope`.
//!
//! The computed values are kept as their canonical text (the lists the
//! properties take are short): this module parses a value into a small
//! model, resolves its lengths for the computed value and serializes it
//! back. The same parsers serve the CSSOM (specified values, shorthand
//! expansion and serialization) through [`specified`], [`expand`] and
//! [`shorthand`].
//!
//! The `<timeline-range-name> <length-percentage>?` grammar is the one of
//! `animation-range`; it is parsed here on its own.

use super::ApplyCtx;
use crate::computed::{ComputedStyle, Length};
use crate::specified_math::{self, Expect};
use crate::values::{self, LengthContext};
use rabbithole_css::Token;
use std::rc::Rc;

/// The longhands, in the order of [`TriggerStyle::values`].
pub static LONGHANDS: [&str; 8] = [
    "timeline-trigger-name",
    "timeline-trigger-source",
    "timeline-trigger-activation-range-start",
    "timeline-trigger-activation-range-end",
    "timeline-trigger-active-range-start",
    "timeline-trigger-active-range-end",
    "animation-trigger",
    "trigger-scope",
];

const INITIAL: [&str; 8] = ["none", "auto", "normal", "normal", "auto", "auto", "none", "none"];

const NAME: usize = 0;
const SOURCE: usize = 1;
const ACT_START: usize = 2;
const ACT_END: usize = 3;
const ACTIVE_START: usize = 4;
const ACTIVE_END: usize = 5;
const ANIMATION: usize = 6;

/// The computed trigger properties of an element: the canonical text of
/// each longhand, empty while it has its initial value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TriggerStyle {
    values: [String; 8],
}

fn index(name: &str) -> Option<usize> {
    LONGHANDS.iter().position(|l| *l == name)
}

/// The longhands a shorthand sets.
pub fn shorthand_longhands(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "timeline-trigger" => Some(&LONGHANDS[..6]),
        "timeline-trigger-activation-range" => Some(&LONGHANDS[2..4]),
        "timeline-trigger-active-range" => Some(&LONGHANDS[4..6]),
        _ => None,
    }
}

/// Whether `name` is one of these properties (shorthands included).
pub fn is_property(name: &str) -> bool {
    matches!(name.as_bytes().first(), Some(b't' | b'a')) && (index(name).is_some() || shorthand_longhands(name).is_some())
}

#[derive(Clone, Copy)]
enum Mode<'a> {
    Specified,
    Computed(&'a LengthContext),
}

// ------------------------------------------------------------------ values

fn num(n: f32) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn px(v: f32) -> String {
    format!("{}px", num((v * 1000.0).round() / 1000.0 + 0.0))
}

fn computed_lp(l: &Length) -> String {
    let pct = |p: f32| format!("{}%", num((p * 1000.0).round() / 1000.0 + 0.0));
    match l {
        Length::Px(v) => px(*v),
        Length::Percent(p) => pct(*p),
        Length::Calc(v, p) if *p == 0.0 => px(*v),
        Length::Calc(v, p) if *v == 0.0 => pct(*p),
        Length::Calc(v, p) if *v < 0.0 => format!("calc({} - {})", pct(*p), px(-*v)),
        Length::Calc(v, p) => format!("calc({} + {})", pct(*p), px(*v)),
        l => px(l.resolve_or_zero(0.0)),
    }
}

/// A `<length-percentage>` component.
fn lp(c: &[Token], mode: Mode) -> Option<String> {
    match c {
        [Token::Percentage(p)] => Some(format!("{}%", num(*p))),
        [Token::Number(n, _)] if *n == 0.0 => Some("0px".into()),
        [Token::Dimension(v, u)] => {
            let value = values::parse_length(c)?;
            Some(match mode {
                Mode::Specified => format!("{}{}", num(*v), u.to_ascii_lowercase()),
                Mode::Computed(ctx) => computed_lp(&value.resolve(ctx)),
            })
        }
        [Token::Function(f), ..] if crate::color_calc::is_math_function(f) => {
            let text = specified_math::serialize(c, Expect::LengthPercentage)?;
            match mode {
                // (`calc(0%)` is a plain percentage, which a range drops.)
                Mode::Specified => Some(match text.strip_prefix("calc(").and_then(|t| t.strip_suffix(')')) {
                    Some(inner) if !inner.contains([' ', '(']) => inner.to_string(),
                    _ => text,
                }),
                Mode::Computed(ctx) => Some(computed_lp(&values::parse_length(c)?.resolve(ctx))),
            }
        }
        _ => None,
    }
}

fn dashed(c: &[Token]) -> Option<String> {
    match c {
        [Token::Ident(s)] if s.starts_with("--") && s.len() > 2 => Some(s.clone()),
        _ => None,
    }
}

fn is_slash(c: &[Token]) -> bool {
    matches!(c, [Token::Delim('/')])
}

/// The comma separated items of a list value (none may be empty).
fn items<'a>(comps: &[&'a [Token]]) -> Option<Vec<Vec<&'a [Token]>>> {
    let list = values::split_commas(comps);
    list.iter().all(|i| !i.is_empty()).then_some(list)
}

fn join(list: &[String]) -> String {
    list.join(", ")
}

// ------------------------------------------------------------------ ranges

/// One end of a range: `normal`, `auto`, an offset or a named range with
/// an optional offset.
#[derive(Debug, Clone, PartialEq)]
enum Rng {
    Normal,
    Auto,
    Len(String),
    Named(String, Option<String>),
}

const RANGE_NAMES: [&str; 6] = ["cover", "contain", "entry", "exit", "entry-crossing", "exit-crossing"];

impl Rng {
    /// The serialization (the default offset is 0% at the start, 100% at
    /// the end).
    fn css(&self, end: bool) -> String {
        match self {
            Rng::Normal => "normal".into(),
            Rng::Auto => "auto".into(),
            Rng::Len(l) => l.clone(),
            Rng::Named(n, None) => n.clone(),
            Rng::Named(n, Some(o)) => {
                if o == if end { "100%" } else { "0%" } {
                    n.clone()
                } else {
                    format!("{n} {o}")
                }
            }
        }
    }
}

fn range(comps: &[&[Token]], i: &mut usize, auto: bool, mode: Mode) -> Option<Rng> {
    let c = *comps.get(*i)?;
    if let Some(k) = values::ident(c) {
        *i += 1;
        return match k.as_str() {
            "normal" => Some(Rng::Normal),
            "auto" if auto => Some(Rng::Auto),
            n if RANGE_NAMES.contains(&n) => {
                let offset = comps.get(*i).and_then(|c| lp(c, mode));
                if offset.is_some() {
                    *i += 1;
                }
                Some(Rng::Named(n.into(), offset))
            }
            _ => None,
        };
    }
    let l = lp(c, mode)?;
    *i += 1;
    Some(Rng::Len(l))
}

/// The end a start implies when none is written.
fn implied(start: &Rng, auto: bool) -> Rng {
    match start {
        Rng::Named(n, _) => Rng::Named(n.clone(), None),
        _ if auto => Rng::Auto,
        _ => Rng::Normal,
    }
}

/// `<range-start> <range-end>?`, stopping at a `/`.
fn pair(comps: &[&[Token]], i: &mut usize, auto: bool, mode: Mode) -> Option<(Rng, Rng)> {
    let start = range(comps, i, auto, mode)?;
    let end = if *i < comps.len() && !is_slash(comps[*i]) { range(comps, i, auto, mode)? } else { implied(&start, auto) };
    Some((start, end))
}

fn pair_css(start: &Rng, end: &Rng, auto: bool) -> String {
    let mut out = start.css(false);
    let end_css = end.css(true);
    if end_css != implied(start, auto).css(true) && !(auto && *end == Rng::Auto) {
        out.push(' ');
        out.push_str(&end_css);
    }
    out
}

fn range_list(comps: &[&[Token]], auto: bool, mode: Mode) -> Option<Vec<Rng>> {
    items(comps)?
        .iter()
        .map(|item| {
            let mut i = 0;
            let r = range(item, &mut i, auto, mode)?;
            (i == item.len()).then_some(r)
        })
        .collect()
}

fn pair_list(comps: &[&[Token]], auto: bool, mode: Mode) -> Option<Vec<(Rng, Rng)>> {
    items(comps)?
        .iter()
        .map(|item| {
            let mut i = 0;
            let p = pair(item, &mut i, auto, mode)?;
            (i == item.len()).then_some(p)
        })
        .collect()
}

// ---------------------------------------------------------------- sources

fn scroll_source(args: &[&[Token]]) -> Option<String> {
    let (mut axis, mut scroller) = (None, None);
    for a in args {
        let k = values::ident(a)?;
        match k.as_str() {
            "block" | "inline" | "x" | "y" if axis.is_none() => axis = Some(k),
            "root" | "nearest" | "self" if scroller.is_none() => scroller = Some(k),
            _ => return None,
        }
    }
    let mut parts = Vec::new();
    parts.extend(scroller.filter(|s| s != "nearest"));
    parts.extend(axis.filter(|a| a != "block"));
    Some(format!("scroll({})", parts.join(" ")))
}

fn view_source(args: &[&[Token]]) -> Option<String> {
    let mut axis = None;
    let mut insets: Vec<(usize, String)> = Vec::new();
    for (i, a) in args.iter().enumerate() {
        if let Some(k) = values::ident(a) {
            match k.as_str() {
                "block" | "inline" | "x" | "y" if axis.is_none() => axis = Some(k),
                "auto" => insets.push((i, "auto".into())),
                _ => return None,
            }
        } else {
            insets.push((i, lp(a, Mode::Specified)?));
        }
    }
    if insets.len() > 2 || insets.windows(2).any(|w| w[1].0 != w[0].0 + 1) {
        return None;
    }
    let mut parts = Vec::new();
    parts.extend(axis.filter(|a| a != "block"));
    let first = insets.first().map(|i| i.1.clone());
    let second = insets.get(1).map(|i| i.1.clone()).or_else(|| first.clone());
    if let (Some(a), Some(b)) = (first, second) {
        if !(a == "auto" && b == "auto") {
            parts.push(if a == b { a } else { format!("{a} {b}") });
        }
    }
    Some(format!("view({})", parts.join(" ")))
}

fn source_item(c: &[Token]) -> Option<String> {
    match c {
        [Token::Ident(s)] => {
            let l = s.to_ascii_lowercase();
            if l == "auto" || l == "none" {
                Some(l)
            } else {
                dashed(c)
            }
        }
        [Token::Function(f), rest @ ..] => {
            let inner = rest.strip_suffix(&[Token::CloseParen])?;
            let args = values::components(inner);
            if f.eq_ignore_ascii_case("scroll") {
                scroll_source(&args)
            } else if f.eq_ignore_ascii_case("view") {
                view_source(&args)
            } else {
                None
            }
        }
        _ => None,
    }
}

// ------------------------------------------------------------- other lists

fn name_item(c: &[Token]) -> Option<String> {
    if values::is_ident(c, "none") {
        Some("none".into())
    } else {
        dashed(c)
    }
}

fn single_list(comps: &[&[Token]], one: impl Fn(&[Token]) -> Option<String>) -> Option<Vec<String>> {
    items(comps)?
        .iter()
        .map(|item| match item.as_slice() {
            [c] => one(c),
            _ => None,
        })
        .collect()
}

const ACTIONS: [&str; 7] = ["none", "play", "play-forwards", "play-backwards", "pause", "reset", "replay"];

/// `none | <dashed-ident> <action>{1,2}`.
fn animation_trigger(comps: &[&[Token]]) -> Option<Vec<String>> {
    items(comps)?
        .iter()
        .map(|item| match item.as_slice() {
            [c] if values::is_ident(c, "none") => Some("none".to_string()),
            [name, actions @ ..] if (1..=2).contains(&actions.len()) => {
                let mut out = dashed(name)?;
                for a in actions {
                    let k = values::ident(a).filter(|k| ACTIONS.contains(&k.as_str()))?;
                    out.push(' ');
                    out.push_str(&k);
                }
                Some(out)
            }
            _ => None,
        })
        .collect()
}

/// `none | all | <dashed-ident>#`.
fn trigger_scope(comps: &[&[Token]]) -> Option<Vec<String>> {
    if let [c] = comps {
        if values::is_ident(c, "none") || values::is_ident(c, "all") {
            return Some(vec![values::ident(c)?]);
        }
    }
    single_list(comps, dashed)
}

// --------------------------------------------------------------- shorthand

/// One `timeline-trigger` entry.
struct Entry {
    name: String,
    source: String,
    activation: (Rng, Rng),
    active: (Rng, Rng),
}

fn entry(item: &[&[Token]], mode: Mode) -> Option<Entry> {
    let mut i = 0;
    let mut name = "none".to_string();
    if let Some(d) = item.first().and_then(|c| dashed(c)) {
        name = d;
        i = 1;
    }
    let mut source = "auto".to_string();
    if let Some(s) = item.get(i).and_then(|c| source_item(c)) {
        source = s;
        i += 1;
    }
    let mut activation = (Rng::Normal, Rng::Normal);
    if item.get(i).is_some_and(|c| !is_slash(c)) {
        activation = pair(item, &mut i, false, mode)?;
    }
    let mut active = (Rng::Auto, Rng::Auto);
    if item.get(i).is_some_and(|c| is_slash(c)) {
        i += 1;
        active = pair(item, &mut i, true, mode)?;
    }
    (i == item.len()).then_some(Entry { name, source, activation, active })
}

impl Entry {
    fn css(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.name != "none" {
            parts.push(self.name.clone());
        } else if self.source.starts_with("--") {
            // (Else the source would read as the name.)
            parts.push("none".into());
        }
        if self.source != "auto" {
            parts.push(self.source.clone());
        }
        if self.activation != (Rng::Normal, Rng::Normal) {
            parts.push(pair_css(&self.activation.0, &self.activation.1, false));
        }
        if self.active != (Rng::Auto, Rng::Auto) {
            parts.push(format!("/ {}", pair_css(&self.active.0, &self.active.1, true)));
        }
        if parts.is_empty() {
            "auto".into()
        } else {
            parts.join(" ")
        }
    }
}

fn css_wide(v: &str) -> bool {
    matches!(v, "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "revert-rule")
}

/// The longhand values of a declaration: `(longhand index, text)`.
fn longhand_values(name: &str, comps: &[&[Token]], mode: Mode) -> Option<Vec<(usize, String)>> {
    let ranges = |l: Vec<Rng>, end: bool| join(&l.iter().map(|r| r.css(end)).collect::<Vec<_>>());
    if let Some(i) = index(name) {
        let text = match i {
            NAME => join(&single_list(comps, name_item)?),
            SOURCE => join(&single_list(comps, source_item)?),
            ACT_START | ACTIVE_START => ranges(range_list(comps, i == ACTIVE_START, mode)?, false),
            ACT_END | ACTIVE_END => ranges(range_list(comps, i == ACTIVE_END, mode)?, true),
            ANIMATION => join(&animation_trigger(comps)?),
            _ => join(&trigger_scope(comps)?),
        };
        return Some(vec![(i, text)]);
    }
    match name {
        "timeline-trigger-activation-range" | "timeline-trigger-active-range" => {
            let active = name.ends_with("active-range");
            let list = pair_list(comps, active, mode)?;
            let base = if active { ACTIVE_START } else { ACT_START };
            Some(vec![
                (base, join(&list.iter().map(|p| p.0.css(false)).collect::<Vec<_>>())),
                (base + 1, join(&list.iter().map(|p| p.1.css(true)).collect::<Vec<_>>())),
            ])
        }
        "timeline-trigger" => {
            let entries: Vec<Entry> = items(comps)?.iter().map(|item| entry(item, mode)).collect::<Option<_>>()?;
            let col = |f: &dyn Fn(&Entry) -> String| join(&entries.iter().map(f).collect::<Vec<_>>());
            Some(vec![
                (NAME, col(&|e| e.name.clone())),
                (SOURCE, col(&|e| e.source.clone())),
                (ACT_START, col(&|e| e.activation.0.css(false))),
                (ACT_END, col(&|e| e.activation.1.css(true))),
                (ACTIVE_START, col(&|e| e.active.0.css(false))),
                (ACTIVE_END, col(&|e| e.active.1.css(true))),
            ])
        }
        _ => None,
    }
}

fn wide_keyword(tokens: &[Token]) -> Option<String> {
    match values::components(tokens).as_slice() {
        [c] => values::ident(c).filter(|k| css_wide(k)),
        _ => None,
    }
}

/// The specified value of a declaration (`None` when invalid): its
/// canonical serialization. `css` writes tokens as text, for values that
/// are substituted later.
pub fn specified(name: &str, tokens: &[Token], css: &dyn Fn(&[Token]) -> String) -> Option<String> {
    if !is_property(name) {
        return None;
    }
    if let Some(k) = wide_keyword(tokens) {
        return Some(k);
    }
    if tokens.iter().any(|t| matches!(t, Token::Function(f) if ["var", "env", "attr", "if"].iter().any(|n| f.eq_ignore_ascii_case(n)) || f.starts_with("--"))) {
        return Some(css(tokens));
    }
    let comps = values::components(tokens);
    let values = longhand_values(name, &comps, Mode::Specified)?;
    if index(name).is_some() {
        return values.into_iter().next().map(|v| v.1);
    }
    let get = |l: &str| values.iter().find(|(i, _)| LONGHANDS[*i] == l).map(|(_, v)| v.clone());
    shorthand(name, &get)
}

/// The longhand values a shorthand sets (CSS-wide keywords apply to each).
pub fn expand(name: &str, value: &str) -> Option<Vec<(&'static str, String)>> {
    let longhands = shorthand_longhands(name)?;
    if css_wide(value) {
        return Some(longhands.iter().map(|l| (*l, value.to_string())).collect());
    }
    let tokens = rabbithole_css::Tokenizer::tokenize(value);
    let comps = values::components(&tokens);
    let values = longhand_values(name, &comps, Mode::Specified)?;
    Some(values.into_iter().map(|(i, v)| (LONGHANDS[i], v)).collect())
}

/// A shorthand from the texts of its longhands: `None` when they cannot
/// form one (a longhand missing, lists of different lengths).
pub fn shorthand(name: &str, get: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let longhands = shorthand_longhands(name)?;
    let texts: Vec<String> = longhands.iter().map(|l| get(l)).collect::<Option<_>>()?;
    if texts.iter().any(|t| css_wide(t)) {
        return texts.iter().all(|t| *t == texts[0]).then(|| texts[0].clone());
    }
    let tokens: Vec<Vec<Token>> = texts.iter().map(|t| rabbithole_css::Tokenizer::tokenize(t)).collect();
    let comps: Vec<Vec<&[Token]>> = tokens.iter().map(|t| values::components(t)).collect();
    let lists: Vec<Vec<Vec<&[Token]>>> = comps.iter().map(|c| items(c)).collect::<Option<_>>()?;
    let n = lists[0].len();
    if lists.iter().any(|l| l.len() != n) {
        return None;
    }
    let rng = |l: usize, k: usize, auto: bool| -> Option<Rng> {
        let item = &lists[l][k];
        let mut p = 0;
        let r = range(item, &mut p, auto, Mode::Specified)?;
        (p == item.len()).then_some(r)
    };
    let single = |l: usize, k: usize| -> Option<&[Token]> {
        match lists[l][k].as_slice() {
            [c] => Some(*c),
            _ => None,
        }
    };
    let active = name.ends_with("active-range");
    let mut out = Vec::new();
    for k in 0..n {
        if name == "timeline-trigger" {
            let e = Entry {
                name: name_item(single(NAME, k)?)?,
                source: source_item(single(SOURCE, k)?)?,
                activation: (rng(ACT_START, k, false)?, rng(ACT_END, k, false)?),
                active: (rng(ACTIVE_START, k, true)?, rng(ACTIVE_END, k, true)?),
            };
            out.push(e.css());
        } else {
            out.push(pair_css(&rng(0, k, active)?, &rng(1, k, active)?, active));
        }
    }
    Some(out.join(", "))
}

// ------------------------------------------------------------- computed

fn value_of(s: &ComputedStyle, i: usize) -> &str {
    match s.trigger.as_deref() {
        Some(t) if !t.values[i].is_empty() => &t.values[i],
        _ => INITIAL[i],
    }
}

/// The computed value of one of these properties.
pub fn computed(s: &ComputedStyle, prop: &str) -> Option<String> {
    if !is_property(prop) {
        return None;
    }
    if let Some(i) = index(prop) {
        return Some(value_of(s, i).to_string());
    }
    let get = |l: &str| index(l).map(|i| value_of(s, i).to_string());
    Some(shorthand(prop, &get).unwrap_or_default())
}

fn set(style: &mut ComputedStyle, i: usize, text: String) {
    let mut t = style.trigger.as_deref().cloned().unwrap_or_default();
    t.values[i] = if text == INITIAL[i] { String::new() } else { text };
    style.trigger = (t != TriggerStyle::default()).then(|| Rc::new(t));
}

/// Apply a declaration of one of these properties; false for any other
/// name. An invalid value is ignored.
pub fn apply(name: &str, comps: &[&[Token]], style: &mut ComputedStyle, ctx: &ApplyCtx) -> bool {
    if !is_property(name) {
        return false;
    }
    if let Some(values) = longhand_values(name, comps, Mode::Computed(&ctx.len)) {
        for (i, text) in values {
            set(style, i, text);
        }
    }
    true
}

/// Copy a property from another style (CSS-wide keywords).
pub fn copy(name: &str, from: &ComputedStyle, to: &mut ComputedStyle) -> bool {
    if !is_property(name) {
        return false;
    }
    let indices: Vec<usize> = match index(name) {
        Some(i) => vec![i],
        None => shorthand_longhands(name).unwrap_or_default().iter().filter_map(|l| index(l)).collect(),
    };
    for i in indices {
        set(to, i, value_of(from, i).to_string());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use rabbithole_css::Tokenizer;

    fn spec(name: &str, value: &str) -> Option<String> {
        specified(name, &Tokenizer::tokenize(value), &|_| String::new())
    }

    fn long(shorthand: &str, value: &str, longhand: &str) -> Option<String> {
        expand(shorthand, value)?.into_iter().find(|(l, _)| *l == longhand).map(|(_, v)| v)
    }

    #[test]
    fn ranges_drop_default_offsets() {
        assert_eq!(spec("timeline-trigger-active-range-start", "cover 0%").as_deref(), Some("cover"));
        assert_eq!(spec("timeline-trigger-active-range-start", "COVER 100%").as_deref(), Some("cover 100%"));
        assert_eq!(spec("timeline-trigger-active-range-end", "cover 100%").as_deref(), Some("cover"));
        assert_eq!(spec("timeline-trigger-active-range-end", "cover 0%").as_deref(), Some("cover 0%"));
        assert_eq!(spec("timeline-trigger-activation-range-start", "0").as_deref(), Some("0px"));
        assert_eq!(spec("timeline-trigger-activation-range-start", "auto"), None);
        assert_eq!(spec("timeline-trigger-active-range-start", "50% contain"), None);
        assert_eq!(spec("timeline-trigger-active-range-start", "exit 1%, cover 2%, contain 0%").as_deref(), Some("exit 1%, cover 2%, contain"));
    }

    #[test]
    fn range_shorthands() {
        assert_eq!(spec("timeline-trigger-active-range", "normal normal").as_deref(), Some("normal normal"));
        assert_eq!(spec("timeline-trigger-active-range", "normal auto").as_deref(), Some("normal"));
        assert_eq!(spec("timeline-trigger-activation-range", "100px normal").as_deref(), Some("100px"));
        assert_eq!(spec("timeline-trigger-activation-range", "entry 0% entry 100%").as_deref(), Some("entry"));
        assert_eq!(long("timeline-trigger-active-range", "normal", "timeline-trigger-active-range-end").as_deref(), Some("auto"));
        assert_eq!(long("timeline-trigger-activation-range", "cover", "timeline-trigger-activation-range-end").as_deref(), Some("cover"));
        assert_eq!(spec("timeline-trigger-activation-range", "1s"), None);
        assert_eq!(spec("timeline-trigger-activation-range", "entry calc(10% - 10%) entry calc(50% + 50%)").as_deref(), Some("entry"));
    }

    #[test]
    fn sources() {
        assert_eq!(spec("timeline-trigger-source", "scroll(y root)").as_deref(), Some("scroll(root y)"));
        assert_eq!(spec("timeline-trigger-source", "view(1px 1px)").as_deref(), Some("view(1px)"));
        assert_eq!(spec("timeline-trigger-source", "view(1px 2px y)").as_deref(), Some("view(y 1px 2px)"));
        assert_eq!(spec("timeline-trigger-source", "view(1px y 3px)"), None);
        assert_eq!(spec("timeline-trigger-source", "auto auto"), None);
    }

    #[test]
    fn timeline_trigger_shorthand() {
        let v = "--my-trigger view() contain 0% contain 100% / cover 0% cover 100%";
        assert_eq!(spec("timeline-trigger", v).as_deref(), Some("--my-trigger view() contain / cover"));
        assert_eq!(long("timeline-trigger", v, "timeline-trigger-active-range-end").as_deref(), Some("cover"));
        assert_eq!(spec("timeline-trigger", "view()").as_deref(), Some("view()"));
        assert_eq!(spec("timeline-trigger", "--t view() normal normal / cover auto").as_deref(), Some("--t view() / cover"));
        assert_eq!(spec("timeline-trigger", "--t view() /"), None);
        assert_eq!(spec("timeline-trigger", "--t view() contain contain cover"), None);
        let name = long("timeline-trigger", "--a, --b", "timeline-trigger-source");
        assert_eq!(name.as_deref(), Some("auto, auto"));
    }

    #[test]
    fn animation_trigger_and_scope() {
        assert_eq!(spec("animation-trigger", "--a play pause, none").as_deref(), Some("--a play pause, none"));
        assert_eq!(spec("animation-trigger", "--abc play --abc play"), None);
        assert_eq!(spec("animation-trigger", "--abc play pause reset"), None);
        assert_eq!(spec("animation-trigger", "--abc"), None);
        assert_eq!(spec("trigger-scope", "--a, --b").as_deref(), Some("--a, --b"));
        assert_eq!(spec("trigger-scope", "none all"), None);
        assert_eq!(spec("trigger-scope", "inherit").as_deref(), Some("inherit"));
    }

    #[test]
    fn computed_values_resolve_lengths() {
        let ctx = LengthContext { zoom: 1.0, font_size: 10.0, root_font_size: 10.0, viewport_w: 800.0, viewport_h: 600.0, ch: 0.5, ex: 0.5, ic: 1.0, lh: 12.0 };
        let comps_of = |v: &str| Tokenizer::tokenize(v);
        let tokens = comps_of("entry 1em");
        let comps = values::components(&tokens);
        let out = longhand_values("timeline-trigger-activation-range-start", &comps, Mode::Computed(&ctx)).unwrap();
        assert_eq!(out[0].1, "entry 10px");
        let tokens = comps_of("exit calc(41% + 1%)");
        let comps = values::components(&tokens);
        let out = longhand_values("timeline-trigger-active-range-end", &comps, Mode::Computed(&ctx)).unwrap();
        assert_eq!(out[0].1, "exit 42%");
    }
}
