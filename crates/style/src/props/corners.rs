//! CSS Borders 4, sizing and shaping the corners. The physical shorthands
//! follow top-to-bottom or left-to-right order. Logical ones stay logical
//! in CSSOM and are mapped to physical corners only in the cascade.
use super::{effects, values, ApplyCtx, ComputedStyle, Length, LengthContext};
use crate::{CornerShape, Direction, WritingMode};
use rabbithole_css::Token;

#[derive(Clone, Copy)]
pub struct Corner {
    index: usize,
    pub shape: &'static str,
    pub radius: &'static str,
}

macro_rules! corner {
    ($id:ident, $i:literal, $side:literal) => {
        const $id: Corner = Corner {
            index: $i,
            shape: concat!("corner-", $side, "-shape"),
            radius: concat!("border-", $side, "-radius"),
        };
    };
}
corner!(TL, 0, "top-left");
corner!(TR, 1, "top-right");
corner!(BR, 2, "bottom-right");
corner!(BL, 3, "bottom-left");
corner!(SS, 4, "start-start");
corner!(SE, 5, "start-end");
corner!(EE, 6, "end-end");
corner!(ES, 7, "end-start");

#[derive(Clone, Copy)]
pub struct Shorthand {
    pub corners: &'static [Corner],
    pub shapes: bool,
}

impl Shorthand {
    pub fn longhands(self) -> impl Iterator<Item = &'static str> {
        self.corners.iter().flat_map(move |c| std::iter::once(c.radius).chain(self.shapes.then_some(c.shape)))
    }

    pub fn indices(self, style: &ComputedStyle) -> impl Iterator<Item = usize> {
        // Physical corners are TL, TR, BR and BL. The logical half of the
        // table starts at block-start inline-start, then follows inline-end.
        let rtl = style.direction == Direction::Rtl;
        let [ss, se, ee, es] = match (style.writing_mode, rtl) {
            (WritingMode::HorizontalTb, false) => [0, 1, 2, 3],
            (WritingMode::HorizontalTb, true) => [1, 0, 3, 2],
            (WritingMode::VerticalRl, false) => [1, 2, 3, 0],
            (WritingMode::VerticalRl, true) => [2, 1, 0, 3],
            (WritingMode::VerticalLr, false) | (WritingMode::SidewaysLr, true) => [0, 3, 2, 1],
            (WritingMode::VerticalLr, true) | (WritingMode::SidewaysLr, false) => [3, 0, 1, 2],
        };
        let map = [0, 1, 2, 3, ss, se, ee, es];
        self.corners.iter().map(move |c| map[c.index])
    }
}

/// Longest groups first, for CSSOM declaration serialization.
pub const SHORTHANDS: &[&str] = &[
    "corner", "border-radius",
    "corner-top", "corner-right", "corner-bottom", "corner-left",
    "corner-block-start", "corner-block-end", "corner-inline-start", "corner-inline-end",
    "border-top-radius", "border-right-radius", "border-bottom-radius", "border-left-radius",
    "border-block-start-radius", "border-block-end-radius", "border-inline-start-radius", "border-inline-end-radius",
    "corner-top-left", "corner-top-right", "corner-bottom-right", "corner-bottom-left",
    "corner-start-start", "corner-start-end", "corner-end-end", "corner-end-start",
];

pub fn shorthand(name: &str) -> Option<Shorthand> {
    let (side, shapes) = match name {
        "corner" => ("", true),
        "border-radius" => ("", false),
        name if name.starts_with("corner-") => (&name[7..], true),
        name => (name.strip_prefix("border-")?.strip_suffix("-radius")?, false),
    };
    let corners: &'static [Corner] = match side {
        "" if name == "corner" || name == "border-radius" => &[TL, TR, BR, BL],
        "top" => &[TL, TR],
        "right" => &[TR, BR],
        "bottom" => &[BL, BR],
        "left" => &[TL, BL],
        "block-start" => &[SS, SE],
        "block-end" => &[ES, EE],
        "inline-start" => &[SS, ES],
        "inline-end" => &[SE, EE],
        "top-left" if shapes => &[TL],
        "top-right" if shapes => &[TR],
        "bottom-right" if shapes => &[BR],
        "bottom-left" if shapes => &[BL],
        "start-start" if shapes => &[SS],
        "start-end" if shapes => &[SE],
        "end-start" if shapes => &[ES],
        "end-end" if shapes => &[EE],
        _ => return None,
    };
    Some(Shorthand { corners, shapes })
}

/// Preserve the original components for specified-value serialization.
/// Missing components reset the corresponding longhands to their initials.
pub struct Value<'a> {
    pub shape: Option<(&'a [Token], CornerShape)>,
    pub x: Option<(&'a [Token], Length)>,
    pub y: Option<(&'a [Token], Length)>,
}

pub fn parse<'a>(group: Shorthand, components: &[&'a [Token]], ctx: &LengthContext) -> Option<Vec<Value<'a>>> {
    let count = group.corners.len();
    if components.is_empty() || components.len() > 13 {
        return None;
    }
    // Both groups must be contiguous. In particular a shape cannot
    // interrupt a pair of radii or come between the two axes.
    let (shapes, radii) = if group.shapes {
        let is_shape = |part: &&&[Token]| effects::corner_shape(part).is_some();
        let first = components.iter().take_while(is_shape).count();
        if first > 0 {
            components.split_at(first)
        } else {
            let last = components.iter().rev().take_while(is_shape).count();
            let (r, s) = components.split_at(components.len() - last);
            (s, r)
        }
    } else {
        (&[][..], components)
    };
    let (h, v) = match radii.iter().position(|t| matches!(t, [Token::Delim('/')])) {
        Some(i) if i == 0 || i + 1 == radii.len() => return None,
        Some(i) => (&radii[..i], &radii[i + 1..]),
        None if count == 1 && radii.len() == 2 => radii.split_at(1),
        None => (radii, radii),
    };
    if shapes.len() > count || h.len() > count || v.len() > count {
        return None;
    }
    let lengths = |axis: &[&'a [Token]]| -> Option<Vec<_>> {
        axis.iter().map(|&t| Some((t, crate::cascade::nonnegative_box_length(t, ctx, false)?))).collect()
    };
    let s = shapes.iter().map(|&t| Some((t, effects::corner_shape(t)?))).collect::<Option<Vec<_>>>()?;
    let x = lengths(h)?;
    let y = lengths(v)?;
    let mut result = Vec::with_capacity(count);
    let s = super::four_corners(&s);
    let x = super::four_corners(&x);
    let y = super::four_corners(&y);
    for i in 0..count {
        result.push(Value { shape: s.map(|a| a[i]), x: x.map(|a| a[i]), y: y.map(|a| a[i]) });
    }
    Some(result)
}

pub(super) fn apply(name: &str, comps: &[&[Token]], style: &mut ComputedStyle, ctx: &ApplyCtx) -> bool {
    let Some(group) = shorthand(name) else { return false };
    if let Some(values) = parse(group, comps, &ctx.len) {
        for (i, v) in group.indices(style).zip(values) {
            if group.shapes {
                style.corner_shape[i] = v.shape.map_or(CornerShape::Round, |(_, k)| k);
            }
            style.border_radii[i] = (v.x.map_or(Length::ZERO, |(_, x)| x), v.y.map_or(Length::ZERO, |(_, y)| y));
        }
        style.border_radius = effects::max_px_radius(&style.border_radii, style.font_size);
    }
    true
}
