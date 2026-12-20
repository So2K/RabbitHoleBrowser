//! `<text>` content model: positioned chunks.

use crate::style::Specified;
use crate::units::{parse_length, parse_number, Length};
use rabbithole_gfx::{Matrix, Rect};
use rabbithole_style::{TextOrientation, WritingMode};
use std::sync::Arc;

/// Inherited whitespace and line spacing are only needed while collecting
/// text. Keep them out of the style stored on every shape in the tree.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TextFlow {
    space: Space,
    height: Option<Length>,
    mode: Option<WritingMode>,
    sideways: bool,
    orientation: Option<TextOrientation>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Space {
    #[default]
    Collapse,
    XmlPreserve,
    PreserveBreaks,
    Preserve,
}

impl TextFlow {
    pub fn apply(&mut self, name: &str, value: &str) {
        match name {
            "xml:space" => match value {
                "preserve" => self.space = Space::XmlPreserve,
                "default" => self.space = Space::Collapse,
                _ => {}
            },
            "white-space" | "white-space-collapse" => {
                let shorthand = name == "white-space";
                self.space = match value.trim().to_ascii_lowercase().as_str() {
                    "pre-line" if shorthand => Space::PreserveBreaks,
                    "pre" | "pre-wrap" if shorthand => Space::Preserve,
                    "nowrap" | "normal" | "wrap" if shorthand => Space::Collapse,
                    "preserve-breaks" => Space::PreserveBreaks,
                    "preserve" | "break-spaces" => Space::Preserve,
                    "preserve-spaces" if !shorthand => Space::XmlPreserve,
                    "initial" | "collapse" => Space::Collapse,
                    _ => return,
                };
            }
            "writing-mode" => {
                let keyword = value.trim().to_ascii_lowercase();
                self.mode = match keyword.as_str() {
                    "vertical-rl" | "tb" | "tb-rl" | "sideways-rl" => Some(WritingMode::VerticalRl),
                    "vertical-lr" | "tb-lr" => Some(WritingMode::VerticalLr),
                    "sideways-lr" => Some(WritingMode::SidewaysLr),
                    "horizontal-tb" | "lr" | "lr-tb" | "rl" | "rl-tb" | "initial" => None,
                    _ => return,
                };
                self.sideways = keyword.starts_with("sideways-");
            }
            "text-orientation" => {
                self.orientation = match value.trim().to_ascii_lowercase().as_str() {
                    "upright" => Some(TextOrientation::Upright),
                    "sideways" | "sideways-right" => Some(TextOrientation::Sideways),
                    "mixed" | "initial" => None,
                    _ => return,
                };
            }
            "line-height" => {
                let value = value.trim().to_ascii_lowercase();
                if matches!(value.as_str(), "normal" | "initial") {
                    self.height = None;
                } else if let Some(h) = parse_number(value.strip_suffix("em").unwrap_or(&value))
                    .map(|v| Length::Percent(v * 100.0)).or_else(|| parse_length(&value))
                {
                    if h.resolve(1.0) >= 0.0 { self.height = Some(h); }
                }
            }
            _ => {}
        }
    }

    pub fn apply_page(&mut self, style: &rabbithole_style::ComputedStyle) {
        self.mode = style.writing_mode.is_vertical().then_some(style.writing_mode);
        self.sideways = style.writing_sideways;
        self.orientation = Some(style.text_orientation);
        self.space = match style.ws_collapse {
            2 => Space::PreserveBreaks,
            1 | 3 => Space::Preserve,
            5 => Space::XmlPreserve,
            _ if self.space == Space::XmlPreserve => Space::XmlPreserve,
            _ => Space::Collapse,
        };
        self.height = style.line_height_number.map(|v| Length::Percent(v * 100.0))
            .or_else(|| style.line_height.map(|h| Length::Px(
                if style.effective_zoom > 0.0 { h / style.effective_zoom } else { h }
            )));
    }

    /// Runs rendered sideways retain horizontal shaping. Upright
    /// vertical glyphs require their own metrics and are not rotated.
    pub fn axis(self) -> Option<WritingMode> {
        if self.orientation == Some(TextOrientation::Upright) && !self.sideways { None } else { self.mode }
    }

    pub fn trims_edges(self) -> bool {
        matches!(self.space, Space::Collapse | Space::PreserveBreaks)
    }

    /// Keep a count across text nodes and span boundaries. Blank lines
    /// take no runs, and a final newline adds no ink or hit region.
    pub fn split(self, text: &str, pending: &mut u32, mut emit: impl FnMut(String, u32)) {
        if matches!(self.space, Space::Collapse | Space::XmlPreserve) {
            let mut line = if self.trims_edges() {
                collapse_ws(text)
            } else {
                text.replace(['\n', '\r', '\t'], " ")
            };
            if *pending != 0 && self.trims_edges() && line.starts_with(' ') { line.remove(0); }
            if !line.is_empty() { emit(line, std::mem::take(pending)); }
            return;
        }
        let normalized;
        let text = if text.contains('\r') {
            normalized = text.replace("\r\n", "\n").replace('\r', "\n");
            &normalized
        } else {
            text
        };
        for part in text.split_inclusive('\n') {
            let end = part.ends_with('\n');
            let part = if end { &part[..part.len() - 1] } else { part };
            let mut line = if self.trims_edges() { collapse_ws(part) } else { part.replace('\t', " ") };
            if self.trims_edges() {
                if end && line.ends_with(' ') { line.pop(); }
                if *pending != 0 && line.starts_with(' ') { line.remove(0); }
            }
            if !line.is_empty() { emit(line, std::mem::take(pending)); }
            if end { *pending = pending.saturating_add(1); }
        }
    }
}

fn collapse_ws(t: &str) -> String {
    let mut out = String::with_capacity(t.len());
    let mut prev_space = false;
    for c in t.chars() {
        if matches!(c, ' ' | '\n' | '\r' | '\t') {
            if !prev_space {
                out.push(' ');
            }
            prev_space = true;
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out
}

/// A run of characters with its own position/style (from `<tspan>`s).
#[derive(Debug, Clone)]
pub struct Chunk {
    /// Absolute x/y when specified (starts a new anchored run).
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub dx: f32,
    pub dy: f32,
    pub text: String,
    /// Lines of one span share its paint, fonts and other properties.
    pub spec: Arc<Specified>,
    pub(crate) flow: TextFlow,
    pub(crate) breaks: u32,
    /// The `<text>` or `<tspan>` holding the characters (hit testing).
    pub dom: rabbithole_dom::NodeId,
    /// The source text node. Retain the identity across line breaks
    /// and positioning lists, even for adjacent runs with shared styles.
    pub source: rabbithole_dom::NodeId,
}

impl Chunk {
    /// A forced break starts a new anchored run at the text origin.
    pub fn position(&self, origin: f32, x: &mut f32, y: &mut f32, size: f32, normal: impl FnOnce() -> f32) {
        if self.breaks > 0 { *x = origin; }
        if let Some(cx) = self.x { *x = cx; }
        if let Some(cy) = self.y { *y = cy; }
        if self.breaks > 0 {
            let step = self.flow.height.map(|h| h.resolve(size)).unwrap_or_else(normal);
            let advance = self.breaks as f32 * step;
            *y += if self.flow.axis() == Some(WritingMode::VerticalLr) { -advance } else { advance };
        }
    }
}

/// A span's opacity applies to the combined drawing of its descendants,
/// including glyphs that overlap. The ranges follow document order.
#[derive(Debug, Clone)]
pub(crate) struct OpacityGroup {
    pub start: usize,
    pub end: usize,
    pub opacity: f32,
}

/// One element's requested advance over all of its addressable text.
#[derive(Debug, Clone)]
pub(crate) struct TextLength {
    pub start: usize,
    pub end: usize,
    pub width: f32,
    pub spacing: bool,
}

impl TextLength {
    pub fn scale(&self, measured: f32) -> Option<f32> {
        if measured <= 0.0 || !measured.is_finite() { return None; }
        let factor = self.width / measured;
        factor.is_finite().then_some(factor)
    }
}

#[derive(Debug, Clone, Default)]
pub struct TextNode {
    pub chunks: Vec<Chunk>,
    pub(crate) groups: Vec<OpacityGroup>,
    pub(crate) lengths: Vec<TextLength>,
    pub(crate) paths: Vec<crate::text_path::TextPath>,
    axis: Option<WritingMode>,
    pub(crate) central: bool,
}

impl TextNode {
    /// Transpose physical x/y lists into the local shaping coordinates
    /// exactly once. Rotation applies to the whole text, including clips.
    pub fn orient(&mut self, flow: TextFlow) {
        let Some(mode) = flow.axis() else { return };
        self.axis = Some(mode);
        self.central = !flow.sideways && flow.orientation != Some(TextOrientation::Sideways);
        let sign = if mode == WritingMode::SidewaysLr { -1.0 } else { 1.0 };
        for c in &mut self.chunks {
            (c.x, c.y) = (c.y.map(|y| y * sign), c.x.map(|x| -x * sign));
            (c.dx, c.dy) = (c.dy * sign, -c.dx * sign);
        }
    }

    pub fn rotation(&self) -> Option<Matrix> {
        let sign = if self.axis? == WritingMode::SidewaysLr { -1.0 } else { 1.0 };
        Some([0.0, sign, -sign, 0.0, 0.0, 0.0])
    }

    pub fn physical_bounds(&self, rect: Rect) -> Rect {
        self.rotation().map_or(rect, |m| crate::units::transform_rect_bounds(&m, rect))
    }

    /// Rough bounding box (0.6em per character) for layer bounds.
    pub fn approx_bbox(&self) -> Option<Rect> {
        let mut x = 0.0f32;
        let mut y = 0.0f32;
        let mut bbox: Option<Rect> = None;
        let size = |c: &Chunk| match c.spec.font_size {
            Some(Length::Px(v)) => v,
            _ => 16.0,
        };
        let width = |c: &Chunk| c.text.chars().count() as f32 * size(c) * 0.6;
        let mut widths = Vec::new();
        if !self.lengths.is_empty() {
            widths.extend(self.chunks.iter().map(width));
            for group in &self.lengths {
                let span = &mut widths[group.start..group.end];
                if let Some(factor) = group.scale(span.iter().sum()) {
                    for w in span { *w *= factor; }
                }
            }
        }
        for (i, c) in self.chunks.iter().enumerate() {
            let size = size(c);
            c.position(self.chunks[0].x.unwrap_or(0.0), &mut x, &mut y, size, || size * 1.2);
            x += c.dx;
            y += c.dy;
            let w = widths.get(i).copied().unwrap_or_else(|| width(c));
            let r = if let Some(path) = self.path(i) {
                let Some(r) = path.bounds(size * 1.5 + y.abs()) else { continue };
                r
            } else {
                Rect::new(x - w, y - size, w * 3.0, size * 1.5)
            };
            bbox = Some(match bbox {
                None => r,
                Some(b) => b.union(&r),
            });
            x += w;
        }
        bbox.map(|r| self.physical_bounds(r))
    }
}

/// Only elements with a position list need an iterator. The values stay
/// borrowed from the DOM until edge whitespace has been removed. Stop
/// consuming a list at the end of its span, even if it has spare entries.
pub(crate) struct Positions<'a> {
    start: usize,
    pub end: usize,
    x: &'a str,
    y: &'a str,
}

impl<'a> Positions<'a> {
    fn take(list: &mut &'a str, basis: f32) -> Option<f32> {
        const SEP: [char; 5] = [',', ' ', '\t', '\n', '\r'];
        if list.is_empty() { return None; }
        let (value, rest) = list.split_at(list.find(SEP).unwrap_or(list.len()));
        *list = rest.trim_start_matches(SEP);
        parse_length(value).map(|v| v.resolve(basis))
    }

    pub fn first(lists: &mut Vec<Self>, start: usize, x: Option<&'a str>, y: Option<&'a str>,
        vw: f32, vh: f32) -> (Option<f32>, Option<f32>, Option<usize>) {
        let x = x.unwrap_or("").trim_start();
        let y = y.unwrap_or("").trim_start();
        let (mut xs, mut ys) = (x, y);
        let first = Self::take(&mut xs, vw);
        let second = Self::take(&mut ys, vh);
        let list = (!xs.is_empty() || !ys.is_empty()).then(|| {
            lists.push(Self { start, end: start, x, y });
            lists.len() - 1
        });
        (first, second, list)
    }
}

impl TextNode {
    pub fn position_lists(&mut self, positions: Vec<Positions>, shift: usize, vw: f32, vh: f32) {
        if positions.is_empty() { return; }
        let mut next = positions.into_iter().peekable();
        let mut active: Vec<Positions> = Vec::new();
        let mut offsets = Vec::with_capacity(self.chunks.len() + 1);
        let mut out = Vec::with_capacity(self.chunks.len());
        for (i, mut c) in self.chunks.drain(..).enumerate() {
            offsets.push(out.len());
            while let Some(p) = next.next_if(|p| p.start <= i + shift) { active.push(p); }
            active.retain(|p| p.end > i + shift && (!p.x.is_empty() || !p.y.is_empty()));
            if !active.is_empty() {
                let text = std::mem::take(&mut c.text);
                let mut start = 0;
                let mut joined = false;
                for (offset, ch) in text.char_indices() {
                    let mut x = None;
                    let mut y = None;
                    for p in &mut active {
                        x = Positions::take(&mut p.x, vw).or(x);
                        y = Positions::take(&mut p.y, vh).or(y);
                    }
                    if x.is_none() && y.is_none() { break; }
                    // A combining mark consumes its entry but stays with
                    // its base. Do not shift that entry to the next glyph.
                    let attached = joined || rabbithole_gfx::font::is_combining(ch) || matches!(ch, '\u{200c}' | '\u{200d}');
                    joined = ch == '\u{200d}';
                    if offset == 0 {
                        c.x = c.x.or(x);
                        c.y = c.y.or(y);
                    } else if !attached && (x.is_some() || y != c.y) {
                        let mut prior = c.clone();
                        prior.text = text[start..offset].to_owned();
                        out.push(prior);
                        c.x = x;
                        c.y = y;
                        c.dx = 0.0;
                        c.dy = 0.0;
                        c.breaks = 0;
                        start = offset;
                    }
                }
                c.text = if start == 0 { text } else { text[start..].to_owned() };
            }
            out.push(c);
        }
        offsets.push(out.len());
        for group in &mut self.groups {
            group.start = offsets[group.start];
            group.end = offsets[group.end];
        }
        for group in &mut self.lengths {
            group.start = offsets[group.start];
            group.end = offsets[group.end];
        }
        for path in &mut self.paths {
            path.start = offsets[path.start];
            path.end = offsets[path.end];
        }
        self.chunks = out;
    }
}
