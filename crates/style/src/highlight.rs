//! Highlight pseudo-element styles (`::selection`) for painting selected
//! text (CSS Pseudo-Elements 4 §3).
//!
//! They are computed on demand, only for the elements that own selected
//! text, so a page pays nothing for them while nothing is selected.

use crate::computed::{Color, ComputedStyle, Length, Shadow, TextDecoration, TextDecorationStyle};
use crate::values::{self, ColorValue};
use rabbithole_dom::NodeId;
use std::collections::HashMap;
use std::rc::Rc;

/// Only highlights with SVG paint overrides need these values.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SvgHighlight {
    pub fill: Option<ColorValue>,
    pub stroke: Option<ColorValue>,
    pub stroke_width: Option<Length>,
}

/// The resolved highlight style of one originating element: `None` fields
/// were not specified by any `::selection` rule along the highlight
/// inheritance chain (or, for non-inherited properties, on the element).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HighlightStyle {
    pub color: Option<Color>,
    /// Independent SVG text paint overrides. These do not suppress the
    /// default selection colors of ordinary HTML text.
    pub svg: Option<Rc<SvgHighlight>>,
    pub background: Option<Color>,
    /// `background-color: currentcolor`: the highlight's text color.
    pub background_is_currentcolor: bool,
    pub shadows: Option<Vec<Shadow>>,
    /// `text-decoration` of the highlight: lines, color, style.
    pub decoration: Option<(TextDecoration, Option<Color>, TextDecorationStyle)>,
}

impl HighlightStyle {
    /// No ordinary text styling applies. SVG fill and stroke are
    /// resolved independently in the inline SVG renderer.
    pub fn is_unstyled(&self) -> bool {
        self.color.is_none() && self.background.is_none() && !self.background_is_currentcolor && self.shadows.is_none() && self.decoration.is_none()
    }
}

/// `::selection` styles by originating element. Elements absent from
/// `by_element` (or every element, when `any` is false) use the defaults.
#[derive(Debug, Clone, Default)]
pub struct SelectionStyles {
    pub any: bool,
    pub by_element: HashMap<NodeId, Rc<HighlightStyle>>,
}

impl SelectionStyles {
    pub fn get(&self, element: NodeId) -> Option<&HighlightStyle> {
        if !self.any {
            return None;
        }
        self.by_element.get(&element).map(|s| &**s).filter(|s| !s.is_unstyled())
    }
}

/// Everything highlighted for painting: the selection's `::selection`
/// styles and the custom highlights (`CSS.highlights`) in painting order
/// (lowest first), each with its ranges and `::highlight()` styles.
#[derive(Debug, Clone, Default)]
pub struct PaintHighlights {
    pub selection: Option<SelectionStyles>,
    pub custom: Vec<(Vec<(rabbithole_dom::BoundaryPoint, rabbithole_dom::BoundaryPoint)>, SelectionStyles)>,
}

/// Default selection colors (the `Highlight` / `HighlightText` system
/// colors).
pub fn default_selection_colors() -> (Color, Color) {
    (crate::color_spaces::system_color("highlight").unwrap_or(Color::rgb(181, 213, 255)), crate::color_spaces::system_color("highlighttext").unwrap_or(Color::rgb(0, 0, 0)))
}

/// Resolve one element's highlight style from its matched `::selection`
/// style (`own`: style and declared property names) and its parent's
/// resolved highlight style. Under highlight inheritance every highlight
/// property the author set reaches the descendants' highlights, so a
/// parent's `background-color` suppresses the UA defaults below it too
/// (CSS Pseudo-Elements 4 §3.5, paired defaults).
pub(crate) fn resolve(own: Option<&(ComputedStyle, Vec<String>)>, parent: Option<&HighlightStyle>) -> HighlightStyle {
    let inherited = parent.cloned().unwrap_or_default();
    let Some((style, names)) = own else {
        return inherited;
    };
    let has = |pred: &dyn Fn(&str) -> bool| names.iter().any(|n| pred(n) || n == "all");
    let ink = |prop: &str, fallback| {
        if !has(&|n| n == prop) { return fallback; }
        let Some((_, tokens)) = style.svg_props.iter().find(|(name, _)| name == prop) else { return fallback };
        if values::is_ident(tokens, "none") {
            Some(ColorValue::Color(Color::TRANSPARENT))
        } else if values::is_ident(tokens, "initial") {
            Some(ColorValue::Color(if prop == "fill" { Color::BLACK } else { Color::TRANSPARENT }))
        } else {
            values::parse_color(tokens).or(fallback)
        }
    };
    let previous = inherited.svg.as_deref().copied().unwrap_or_default();
    let mut svg = SvgHighlight {
        fill: ink("fill", previous.fill),
        stroke: ink("stroke", previous.stroke),
        stroke_width: previous.stroke_width,
    };
    if has(&|name| name == "stroke-width") {
        if let Some((name, tokens)) = style.svg_props.iter().find(|(name, _)| name == "stroke-width") {
            // The cascade already canonicalized literals and resolved
            // relative units. Percentages still use the SVG viewport.
            use rabbithole_css::Token;
            svg.stroke_width = match tokens.as_slice() {
                [Token::Number(px, _)] => Some(Length::Px(*px as f32)),
                [Token::Dimension(px, u)] if u == "px" => Some(Length::Px(*px)),
                [Token::Percentage(p)] => Some(Length::Percent(*p)),
                [Token::Ident(word)] if word.eq_ignore_ascii_case("initial") => Some(Length::Px(1.0)),
                _ => crate::cascade::svg_stroke_lengths(name, tokens, &values::calc_context())
                    .and_then(|mut lengths| lengths.pop()).or(previous.stroke_width),
            };
        }
    }
    HighlightStyle {
        svg: if svg == previous { inherited.svg } else { Some(Rc::new(svg)) },
        color: if has(&|n| n == "color") { Some(style.color) } else { inherited.color },
        background: if has(&|n| n == "background" || n == "background-color") { Some(style.background_color) } else if has(&|n| n == "background-color:currentcolor") { None } else { inherited.background },
        background_is_currentcolor: if has(&|n| n == "background" || n == "background-color") { false } else { has(&|n| n == "background-color:currentcolor") || inherited.background_is_currentcolor },
        shadows: if has(&|n| n == "text-shadow") { Some(style.text_shadow.clone()) } else { inherited.shadows },
        decoration: if has(&|n| n.starts_with("text-decoration")) { Some((style.text_decoration, style.text_decoration_color, style.text_decoration_style)) } else { inherited.decoration },
    }
}
