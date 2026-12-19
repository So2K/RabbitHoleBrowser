//! CSS Scroll-driven Animations 1: `animation-timeline`,
//! `animation-range-*`, `scroll-timeline-*`, `view-timeline-*` and
//! `timeline-scope`.
//!
//! The computed values live in [`TimelineProps`] (`ComputedStyle::timelines`,
//! `None` = all initial); every list property keeps its own length (as
//! computed values must), and [`finish`] copies the per-animation entries
//! onto `ComputedStyle::animations` (`Animation::timeline`,
//! `range_start`, `range_end`), repeating the lists to the number of
//! animations.

use crate::computed::*;
use crate::values;
use rabbithole_css::Token;
use std::sync::{Arc, OnceLock};

use super::ApplyCtx;
use crate::values::LengthContext;

/// `<axis>`: `block | inline | x | y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum TimelineAxis {
    #[default]
    Block,
    Inline,
    X,
    Y,
}

impl TimelineAxis {
    pub fn parse(keyword: &str) -> Option<Self> {
        match keyword {
            "block" => Some(Self::Block),
            "inline" => Some(Self::Inline),
            "x" => Some(Self::X),
            "y" => Some(Self::Y),
            _ => None,
        }
    }

    pub fn css(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Inline => "inline",
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

/// `<scroller>`: `root | nearest | self`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scroller {
    #[default]
    Nearest,
    Root,
    SelfElement,
}

impl Scroller {
    pub fn parse(keyword: &str) -> Option<Self> {
        match keyword {
            "nearest" => Some(Self::Nearest),
            "root" => Some(Self::Root),
            "self" => Some(Self::SelfElement),
            _ => None,
        }
    }

    pub fn css(self) -> &'static str {
        match self {
            Self::Nearest => "nearest",
            Self::Root => "root",
            Self::SelfElement => "self",
        }
    }
}

/// `<timeline-range-name>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeName {
    Cover,
    Contain,
    Entry,
    Exit,
    EntryCrossing,
    ExitCrossing,
}

impl RangeName {
    pub fn parse(keyword: &str) -> Option<Self> {
        match keyword {
            "cover" => Some(Self::Cover),
            "contain" => Some(Self::Contain),
            "entry" => Some(Self::Entry),
            "exit" => Some(Self::Exit),
            "entry-crossing" => Some(Self::EntryCrossing),
            "exit-crossing" => Some(Self::ExitCrossing),
            _ => None,
        }
    }

    pub fn css(self) -> &'static str {
        match self {
            Self::Cover => "cover",
            Self::Contain => "contain",
            Self::Entry => "entry",
            Self::Exit => "exit",
            Self::EntryCrossing => "entry-crossing",
            Self::ExitCrossing => "exit-crossing",
        }
    }
}

/// `view-timeline-inset` for one timeline: the start and end insets
/// (`Length::Auto` = `auto`; otherwise `Px`, `Percent`, `Calc` or `Math`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewInset {
    pub start: Length,
    pub end: Length,
}

impl Default for ViewInset {
    fn default() -> Self {
        ViewInset { start: Length::Auto, end: Length::Auto }
    }
}

/// One `animation-timeline` entry.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum TimelineSpec {
    /// `auto`: the document timeline.
    #[default]
    Auto,
    /// `none`: no timeline (the animation does not run).
    None,
    /// A `<dashed-ident>` naming a scroll/view timeline (case-sensitive,
    /// with the leading `--`).
    Named(Arc<str>),
    /// `scroll(<scroller> <axis>)`.
    Scroll { scroller: Scroller, axis: TimelineAxis },
    /// `view(<axis> <inset>)`.
    View { axis: TimelineAxis, inset: ViewInset },
}

/// One `animation-range-start` / `animation-range-end` entry.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum RangeEdge {
    /// `normal`: the start / end of the timeline's default range.
    #[default]
    Normal,
    /// `[<timeline-range-name>] <length-percentage>`: the offset is always
    /// explicit (an omitted one is `0%` for the start and `100%` for the
    /// end).
    At { name: Option<RangeName>, offset: Length },
}

/// `view-timeline-name` / `scroll-timeline-name` entry (`None` = `none`).
pub type TimelineName = Option<Arc<str>>;

/// `timeline-scope`.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum TimelineScope {
    #[default]
    None,
    All,
    Names(Arc<[Arc<str>]>),
}

/// The computed values of the scroll-driven animation properties. Every
/// list holds at least one entry.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineProps {
    pub animation_timeline: Vec<TimelineSpec>,
    pub animation_range_start: Vec<RangeEdge>,
    pub animation_range_end: Vec<RangeEdge>,
    pub scroll_timeline_name: Vec<TimelineName>,
    pub scroll_timeline_axis: Vec<TimelineAxis>,
    pub view_timeline_name: Vec<TimelineName>,
    pub view_timeline_axis: Vec<TimelineAxis>,
    pub view_timeline_inset: Vec<ViewInset>,
    pub timeline_scope: TimelineScope,
}

impl Default for TimelineProps {
    fn default() -> Self {
        TimelineProps {
            animation_timeline: vec![TimelineSpec::Auto],
            animation_range_start: vec![RangeEdge::Normal],
            animation_range_end: vec![RangeEdge::Normal],
            scroll_timeline_name: vec![None],
            scroll_timeline_axis: vec![TimelineAxis::Block],
            view_timeline_name: vec![None],
            view_timeline_axis: vec![TimelineAxis::Block],
            view_timeline_inset: vec![ViewInset::default()],
            timeline_scope: TimelineScope::None,
        }
    }
}

static INITIAL: OnceLock<TimelineProps> = OnceLock::new();

impl ComputedStyle {
    /// The scroll-driven animation properties (the initial values when
    /// none was set).
    pub fn timeline_props(&self) -> &TimelineProps {
        match &self.timelines {
            Some(p) => &**p,
            None => INITIAL.get_or_init(TimelineProps::default),
        }
    }

    fn timeline_props_mut(&mut self) -> &mut TimelineProps {
        std::rc::Rc::make_mut(self.timelines.get_or_insert_with(|| std::rc::Rc::new(TimelineProps::default())))
    }
}

// ------------------------------------------------------------- serialization

fn number(v: f32) -> String {
    let r = (v as f64 * 1e5).round() / 1e5;
    format!("{r}")
}

/// A computed `<length-percentage>` (or `auto`).
pub fn length_css(l: &Length) -> String {
    match l {
        Length::Px(v) => format!("{}px", number(*v)),
        Length::Percent(p) => format!("{}%", number(*p)),
        Length::Calc(v, p) if *p == 0.0 => format!("{}px", number(*v)),
        Length::Calc(v, p) if *v == 0.0 => format!("{}%", number(*p)),
        Length::Calc(v, p) => MathNode::Leaf(*v, *p).to_css(),
        Length::Math(id) => math_node(*id).map(|n| n.to_css()).unwrap_or_default(),
        Length::Auto => "auto".into(),
        Length::MinContent => "min-content".into(),
        Length::MaxContent => "max-content".into(),
        Length::FitContent => "fit-content".into(),
    }
}

impl ViewInset {
    /// `auto` / `<start>` / `<start> <end>` (one value when equal).
    pub fn css(&self) -> String {
        let (s, e) = (length_css(&self.start), length_css(&self.end));
        if s == e { s } else { format!("{s} {e}") }
    }
}

impl TimelineSpec {
    pub fn css(&self) -> String {
        match self {
            Self::Auto => "auto".into(),
            Self::None => "none".into(),
            Self::Named(n) => n.to_string(),
            Self::Scroll { scroller, axis } => {
                let mut parts = Vec::new();
                if *scroller != Scroller::Nearest {
                    parts.push(scroller.css());
                }
                if *axis != TimelineAxis::Block {
                    parts.push(axis.css());
                }
                format!("scroll({})", parts.join(" "))
            }
            Self::View { axis, inset } => {
                let mut parts = Vec::new();
                if *axis != TimelineAxis::Block {
                    parts.push(axis.css().to_string());
                }
                if *inset != ViewInset::default() {
                    parts.push(inset.css());
                }
                format!("view({})", parts.join(" "))
            }
        }
    }
}

impl RangeEdge {
    /// The serialization of a start (`start`) or end edge: the default
    /// offset (`0%` / `100%`) after a name is omitted.
    pub fn css(&self, start: bool) -> String {
        match self {
            Self::Normal => "normal".into(),
            Self::At { name: Some(name), offset } => {
                let default = if start { 0.0 } else { 100.0 };
                if matches!(offset, Length::Percent(p) if *p == default) {
                    name.css().to_string()
                } else {
                    format!("{} {}", name.css(), length_css(offset))
                }
            }
            Self::At { name: None, offset } => length_css(offset),
        }
    }
}

/// The `animation-range` shorthand for one start/end pair.
pub fn range_shorthand_css(start: &RangeEdge, end: &RangeEdge) -> String {
    let s = start.css(true);
    let omit_end = match (start, end) {
        (RangeEdge::Normal, RangeEdge::Normal) => true,
        (RangeEdge::At { name: None, .. }, RangeEdge::Normal) => true,
        (RangeEdge::At { name: None, .. }, RangeEdge::At { name: None, offset: Length::Percent(p) }) => *p == 100.0,
        (RangeEdge::At { name: Some(a), .. }, RangeEdge::At { name: Some(b), offset: Length::Percent(p) }) => a == b && *p == 100.0,
        _ => false,
    };
    if omit_end { s } else { format!("{s} {}", end.css(false)) }
}

impl TimelineScope {
    pub fn css(&self) -> String {
        match self {
            Self::None => "none".into(),
            Self::All => "all".into(),
            Self::Names(n) => n.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(", "),
        }
    }
}

fn name_css(n: &TimelineName) -> String {
    n.as_deref().unwrap_or("none").to_string()
}

fn join<T>(list: &[T], f: impl Fn(&T) -> String) -> String {
    list.iter().map(f).collect::<Vec<_>>().join(", ")
}

/// The longhands and shorthands of this module.
pub fn property(name: &str) -> bool {
    matches!(
        name,
        "animation-timeline" | "animation-range" | "animation-range-start" | "animation-range-end" | "scroll-timeline" | "scroll-timeline-name"
            | "scroll-timeline-axis" | "view-timeline" | "view-timeline-name" | "view-timeline-axis" | "view-timeline-inset" | "timeline-scope"
    )
}

/// The computed value of a property of this module as a string (`None` =
/// not one of them, or a shorthand that cannot be represented).
pub fn computed_css(style: &ComputedStyle, name: &str) -> Option<String> {
    let t = style.timeline_props();
    Some(match name {
        "animation-timeline" => join(&t.animation_timeline, TimelineSpec::css),
        "animation-range-start" => join(&t.animation_range_start, |e| e.css(true)),
        "animation-range-end" => join(&t.animation_range_end, |e| e.css(false)),
        "animation-range" => {
            if t.animation_range_start.len() != t.animation_range_end.len() {
                return Some(String::new());
            }
            join(&t.animation_range_start.iter().zip(&t.animation_range_end).collect::<Vec<_>>(), |(s, e)| range_shorthand_css(s, e))
        }
        "scroll-timeline-name" => join(&t.scroll_timeline_name, name_css),
        "scroll-timeline-axis" => join(&t.scroll_timeline_axis, |a| a.css().to_string()),
        "view-timeline-name" => join(&t.view_timeline_name, name_css),
        "view-timeline-axis" => join(&t.view_timeline_axis, |a| a.css().to_string()),
        "view-timeline-inset" => join(&t.view_timeline_inset, ViewInset::css),
        "timeline-scope" => t.timeline_scope.css(),
        "scroll-timeline" => {
            let n = t.scroll_timeline_name.len();
            if t.scroll_timeline_axis.len() != n {
                return Some(String::new());
            }
            join(&t.scroll_timeline_name.iter().zip(&t.scroll_timeline_axis).collect::<Vec<_>>(), |(name, axis)| {
                let mut s = name_css(name);
                if **axis != TimelineAxis::Block {
                    s = format!("{s} {}", axis.css());
                }
                s
            })
        }
        "view-timeline" => {
            let n = t.view_timeline_name.len();
            if t.view_timeline_axis.len() != n || t.view_timeline_inset.len() != n {
                return Some(String::new());
            }
            let items: Vec<_> = (0..n).map(|i| (&t.view_timeline_name[i], &t.view_timeline_axis[i], &t.view_timeline_inset[i])).collect();
            join(&items, |(name, axis, inset)| {
                let mut s = name_css(name);
                if **axis != TimelineAxis::Block {
                    s = format!("{s} {}", axis.css());
                }
                if **inset != ViewInset::default() {
                    s = format!("{s} {}", inset.css());
                }
                s
            })
        }
        _ => return None,
    })
}

/// Whether `animation-timeline` and `animation-range-*` are all initial
/// (the `animation` shorthand can only be serialized then).
pub fn animation_reset_initial(style: &ComputedStyle) -> bool {
    let t = style.timeline_props();
    t.animation_timeline == [TimelineSpec::Auto] && t.animation_range_start == [RangeEdge::Normal] && t.animation_range_end == [RangeEdge::Normal]
}

// ------------------------------------------------------------------- parsing

fn dashed(c: &[Token]) -> Option<Arc<str>> {
    match c {
        [Token::Ident(s)] if s.starts_with("--") && s.len() > 2 => Some(Arc::from(s.as_str())),
        _ => None,
    }
}

/// One `<length-percentage>` (no `auto`).
pub fn length_percentage(c: &[Token], ctx: &LengthContext) -> Option<Length> {
    if let [Token::Number(n, _)] = c {
        return (*n == 0.0).then_some(Length::Px(0.0));
    }
    if values::ident(c).is_some() {
        return None;
    }
    let l = super::len_no_auto(c, ctx)?;
    matches!(l, Length::Px(_) | Length::Percent(_) | Length::Calc(..) | Length::Math(_)).then_some(l)
}

/// One `<inset-value>` of `view-timeline-inset`: `auto | <length-percentage>`.
fn inset_value(c: &[Token], ctx: &LengthContext) -> Option<Length> {
    if values::is_ident(c, "auto") {
        return Some(Length::Auto);
    }
    length_percentage(c, ctx)
}

/// `[ auto | <length-percentage> ]{1,2}`.
fn inset_pair(comps: &[&[Token]], ctx: &LengthContext) -> Option<ViewInset> {
    match comps {
        [a] => {
            let a = inset_value(a, ctx)?;
            Some(ViewInset { start: a, end: a })
        }
        [a, b] => Some(ViewInset { start: inset_value(a, ctx)?, end: inset_value(b, ctx)? }),
        _ => None,
    }
}

fn axis_of(c: &[Token]) -> Option<TimelineAxis> {
    TimelineAxis::parse(&values::ident(c)?)
}

/// `view-timeline-inset` for one timeline.
pub fn parse_inset(comps: &[&[Token]], ctx: &LengthContext) -> Option<ViewInset> {
    inset_pair(comps, ctx)
}

/// `<axis> || <'view-timeline-inset'>` (the arguments of `view()` and the
/// tail of the `view-timeline` shorthand). The inset parts must be
/// adjacent.
pub fn parse_axis_and_inset(comps: &[&[Token]], ctx: &LengthContext) -> Option<(TimelineAxis, ViewInset)> {
    let axes: Vec<usize> = (0..comps.len()).filter(|i| axis_of(comps[*i]).is_some()).collect();
    match axes.as_slice() {
        [] if comps.is_empty() => Some((TimelineAxis::Block, ViewInset::default())),
        [] => Some((TimelineAxis::Block, inset_pair(comps, ctx)?)),
        [p] => {
            let axis = axis_of(comps[*p])?;
            let rest: Vec<&[Token]> = if *p == 0 {
                comps[1..].to_vec()
            } else if *p == comps.len() - 1 {
                comps[..*p].to_vec()
            } else {
                return None;
            };
            if rest.is_empty() {
                Some((axis, ViewInset::default()))
            } else {
                Some((axis, inset_pair(&rest, ctx)?))
            }
        }
        _ => None,
    }
}

/// `scroll([<scroller> || <axis>]?)` arguments.
fn parse_scroll_args(comps: &[&[Token]]) -> Option<(Scroller, TimelineAxis)> {
    let (mut scroller, mut axis) = (None, None);
    for c in comps {
        let k = values::ident(c)?;
        if let Some(s) = Scroller::parse(&k) {
            if scroller.replace(s).is_some() {
                return None;
            }
        } else if let Some(a) = TimelineAxis::parse(&k) {
            if axis.replace(a).is_some() {
                return None;
            }
        } else {
            return None;
        }
    }
    Some((scroller.unwrap_or_default(), axis.unwrap_or_default()))
}

/// One `animation-timeline` entry (a single component).
pub fn parse_timeline(item: &[&[Token]], ctx: &LengthContext) -> Option<TimelineSpec> {
    let [c] = item else { return None };
    if let [Token::Function(f), ..] = c {
        let args = values::components(values::strip_function(c));
        // (The `strip_function` of a function with a missing `)` still
        // yields its arguments.)
        return match f.to_ascii_lowercase().as_str() {
            "scroll" => parse_scroll_args(&args).map(|(scroller, axis)| TimelineSpec::Scroll { scroller, axis }),
            "view" => parse_axis_and_inset(&args, ctx).map(|(axis, inset)| TimelineSpec::View { axis, inset }),
            _ => None,
        };
    }
    if values::is_ident(c, "auto") {
        return Some(TimelineSpec::Auto);
    }
    if values::is_ident(c, "none") {
        return Some(TimelineSpec::None);
    }
    dashed(c).map(TimelineSpec::Named)
}

/// A comma-separated list of single-component entries.
fn parse_list<T>(comps: &[&[Token]], f: impl Fn(&[&[Token]]) -> Option<T>) -> Option<Vec<T>> {
    let items = values::split_commas(comps);
    if items.iter().any(|i| i.is_empty()) {
        return None;
    }
    items.iter().map(|i| f(i)).collect()
}

fn parse_name(item: &[&[Token]]) -> Option<TimelineName> {
    let [c] = item else { return None };
    if values::is_ident(c, "none") {
        return Some(None);
    }
    dashed(c).map(Some)
}

fn parse_axis_item(item: &[&[Token]]) -> Option<TimelineAxis> {
    let [c] = item else { return None };
    axis_of(c)
}

/// One range edge at the start of `comps`: `normal | <length-percentage> |
/// <timeline-range-name> <length-percentage>?`, and the components used.
pub fn parse_edge(comps: &[&[Token]], start: bool, ctx: &LengthContext) -> Option<(RangeEdge, usize)> {
    let first = comps.first()?;
    if let Some(k) = values::ident(first) {
        if k == "normal" {
            return Some((RangeEdge::Normal, 1));
        }
        let name = RangeName::parse(&k)?;
        let default = Length::Percent(if start { 0.0 } else { 100.0 });
        return match comps.get(1).and_then(|c| length_percentage(c, ctx)) {
            Some(offset) => Some((RangeEdge::At { name: Some(name), offset }, 2)),
            None => Some((RangeEdge::At { name: Some(name), offset: default }, 1)),
        };
    }
    Some((RangeEdge::At { name: None, offset: length_percentage(first, ctx)? }, 1))
}

fn parse_edge_item(item: &[&[Token]], start: bool, ctx: &LengthContext) -> Option<RangeEdge> {
    let (edge, used) = parse_edge(item, start, ctx)?;
    (used == item.len()).then_some(edge)
}

/// One `animation-range` entry: `<start> <end>?` (an omitted end repeats
/// the start's name at `100%`, or is `normal` without one).
pub fn parse_range_pair(item: &[&[Token]], ctx: &LengthContext) -> Option<(RangeEdge, RangeEdge)> {
    let (start, used) = parse_edge(item, true, ctx)?;
    let rest = &item[used..];
    if rest.is_empty() {
        let end = match start {
            RangeEdge::At { name: Some(name), .. } => RangeEdge::At { name: Some(name), offset: Length::Percent(100.0) },
            _ => RangeEdge::Normal,
        };
        return Some((start, end));
    }
    let (end, used) = parse_edge(rest, false, ctx)?;
    (used == rest.len()).then_some((start, end))
}

fn parse_scope(comps: &[&[Token]]) -> Option<TimelineScope> {
    if let [c] = comps {
        if values::is_ident(c, "none") {
            return Some(TimelineScope::None);
        }
        if values::is_ident(c, "all") {
            return Some(TimelineScope::All);
        }
    }
    let names = parse_list(comps, |item| match item {
        [c] => dashed(c),
        _ => None,
    })?;
    Some(TimelineScope::Names(names.into()))
}

/// Whether the declaration `name: value` is valid (for `CSS.supports` and
/// `@supports`).
pub fn valid(name: &str, comps: &[&[Token]], ctx: &LengthContext) -> bool {
    let mut probe = ComputedStyle::initial();
    property(name) && applied(name, comps, &mut probe, ctx)
}

fn shorthand_pairs<T>(comps: &[&[Token]], f: impl Fn(&[&[Token]]) -> Option<T>) -> Option<Vec<T>> {
    parse_list(comps, f)
}

/// `scroll-timeline: [<name> <axis>?]#`.
fn parse_scroll_timeline(comps: &[&[Token]]) -> Option<(Vec<TimelineName>, Vec<TimelineAxis>)> {
    let items = shorthand_pairs(comps, |item| match item {
        [n] => Some((parse_name(&[*n])?, TimelineAxis::Block)),
        [n, a] => Some((parse_name(&[*n])?, axis_of(a)?)),
        _ => None,
    })?;
    Some(items.into_iter().unzip())
}

/// `view-timeline: [<name> [<axis> || <inset>]?]#`.
fn parse_view_timeline(comps: &[&[Token]], ctx: &LengthContext) -> Option<(Vec<TimelineName>, Vec<TimelineAxis>, Vec<ViewInset>)> {
    let items = shorthand_pairs(comps, |item| {
        let (n, rest) = item.split_first()?;
        let name = parse_name(&[*n])?;
        let (axis, inset) = parse_axis_and_inset(rest, ctx)?;
        Some((name, axis, inset))
    })?;
    let mut out = (Vec::new(), Vec::new(), Vec::new());
    for (n, a, i) in items {
        out.0.push(n);
        out.1.push(a);
        out.2.push(i);
    }
    Some(out)
}

/// Apply a declaration of this module; false when `name` is not one of its
/// properties (an invalid value leaves the style alone).
pub fn apply(name: &str, comps: &[&[Token]], style: &mut ComputedStyle, ctx: &ApplyCtx) -> bool {
    if !property(name) {
        return false;
    }
    applied(name, comps, style, &ctx.len);
    true
}

/// Apply `name: comps`; whether the value was valid.
fn applied(name: &str, comps: &[&[Token]], style: &mut ComputedStyle, ctx: &LengthContext) -> bool {
    match name {
        "animation-timeline" => match parse_list(comps, |i| parse_timeline(i, ctx)) {
            Some(v) => style.timeline_props_mut().animation_timeline = v,
            None => return false,
        },
        "animation-range-start" => match parse_list(comps, |i| parse_edge_item(i, true, ctx)) {
            Some(v) => style.timeline_props_mut().animation_range_start = v,
            None => return false,
        },
        "animation-range-end" => match parse_list(comps, |i| parse_edge_item(i, false, ctx)) {
            Some(v) => style.timeline_props_mut().animation_range_end = v,
            None => return false,
        },
        "animation-range" => match parse_list(comps, |i| parse_range_pair(i, ctx)) {
            Some(v) => {
                let p = style.timeline_props_mut();
                (p.animation_range_start, p.animation_range_end) = v.into_iter().unzip();
            }
            None => return false,
        },
        "scroll-timeline-name" => match parse_list(comps, parse_name) {
            Some(v) => style.timeline_props_mut().scroll_timeline_name = v,
            None => return false,
        },
        "scroll-timeline-axis" => match parse_list(comps, parse_axis_item) {
            Some(v) => style.timeline_props_mut().scroll_timeline_axis = v,
            None => return false,
        },
        "view-timeline-name" => match parse_list(comps, parse_name) {
            Some(v) => style.timeline_props_mut().view_timeline_name = v,
            None => return false,
        },
        "view-timeline-axis" => match parse_list(comps, parse_axis_item) {
            Some(v) => style.timeline_props_mut().view_timeline_axis = v,
            None => return false,
        },
        "view-timeline-inset" => match parse_list(comps, |i| parse_inset(i, ctx)) {
            Some(v) => style.timeline_props_mut().view_timeline_inset = v,
            None => return false,
        },
        "timeline-scope" => match parse_scope(comps) {
            Some(v) => style.timeline_props_mut().timeline_scope = v,
            None => return false,
        },
        "scroll-timeline" => match parse_scroll_timeline(comps) {
            Some((names, axes)) => {
                let p = style.timeline_props_mut();
                p.scroll_timeline_name = names;
                p.scroll_timeline_axis = axes;
            }
            None => return false,
        },
        "view-timeline" => match parse_view_timeline(comps, ctx) {
            Some((names, axes, insets)) => {
                let p = style.timeline_props_mut();
                p.view_timeline_name = names;
                p.view_timeline_axis = axes;
                p.view_timeline_inset = insets;
            }
            None => return false,
        },
        _ => return false,
    }
    true
}

/// `inherit` / `initial` / `unset`: take `prop` (or the properties a
/// shorthand sets) from `from`.
pub fn copy(prop: &str, from: &ComputedStyle, to: &mut ComputedStyle) {
    let src = from.timeline_props();
    let initial = from.timelines.is_none() && to.timelines.is_none();
    if initial {
        return;
    }
    let dst = to.timeline_props_mut();
    let all = |p: &str| matches!(p, "animation");
    if all(prop) || matches!(prop, "animation-timeline") {
        dst.animation_timeline = src.animation_timeline.clone();
    }
    if all(prop) || matches!(prop, "animation-range" | "animation-range-start") {
        dst.animation_range_start = src.animation_range_start.clone();
    }
    if all(prop) || matches!(prop, "animation-range" | "animation-range-end") {
        dst.animation_range_end = src.animation_range_end.clone();
    }
    if matches!(prop, "scroll-timeline" | "scroll-timeline-name") {
        dst.scroll_timeline_name = src.scroll_timeline_name.clone();
    }
    if matches!(prop, "scroll-timeline" | "scroll-timeline-axis") {
        dst.scroll_timeline_axis = src.scroll_timeline_axis.clone();
    }
    if matches!(prop, "view-timeline" | "view-timeline-name") {
        dst.view_timeline_name = src.view_timeline_name.clone();
    }
    if matches!(prop, "view-timeline" | "view-timeline-axis") {
        dst.view_timeline_axis = src.view_timeline_axis.clone();
    }
    if matches!(prop, "view-timeline" | "view-timeline-inset") {
        dst.view_timeline_inset = src.view_timeline_inset.clone();
    }
    if prop == "timeline-scope" {
        dst.timeline_scope = src.timeline_scope.clone();
    }
    if *dst == TimelineProps::default() {
        to.timelines = None;
    }
}

/// The `animation` shorthand resets `animation-timeline` and
/// `animation-range-*` (reset-only sub-properties).
pub fn reset_animation(style: &mut ComputedStyle) {
    if style.timelines.is_none() {
        return;
    }
    let p = style.timeline_props_mut();
    let d = TimelineProps::default();
    p.animation_timeline = d.animation_timeline;
    p.animation_range_start = d.animation_range_start;
    p.animation_range_end = d.animation_range_end;
    if *p == TimelineProps::default() {
        style.timelines = None;
    }
}

/// Copy the timeline and range entries onto the animations (after all
/// declarations are applied): the lists repeat to the number of animations.
pub fn finish(style: &mut ComputedStyle) {
    if style.animations.is_empty() {
        return;
    }
    let (timelines, starts, ends) = {
        let t = style.timeline_props();
        (t.animation_timeline.clone(), t.animation_range_start.clone(), t.animation_range_end.clone())
    };
    for (i, a) in style.animations.iter_mut().enumerate() {
        a.timeline = timelines[i % timelines.len()].clone();
        a.range_start = starts[i % starts.len()];
        a.range_end = ends[i % ends.len()];
    }
}
