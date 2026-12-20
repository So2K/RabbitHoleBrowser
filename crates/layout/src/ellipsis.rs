//! Inline overflow affects ink, never the line's geometry. A scroller
//! keeps a single measured marker and fits the visible visual runs when
//! building the display list (CSS Overflow 3 §6.1).

use crate::bidi::{LRO_CH, RLO_CH};
use crate::block::Layouter;
use crate::inline::{extends_cluster, TextMetrics};
use crate::tree::{is_word_separator, DecorationInfo, Fragment, FragmentKind, LayoutBox, LineBox, NO_SRC};
use crate::text::Measurer;
use rabbithole_gfx::{Color, Rect};
use rabbithole_style::{ComputedStyle, Direction, TextOverflow, Visibility};
use std::borrow::Cow;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub(crate) struct InlineOverflow {
    pub end: f32,
    pub marker: Option<Marker>,
}

#[derive(Clone, Debug)]
pub(crate) struct Marker {
    text: MarkerText,
    reversed: Option<Box<Vec<usize>>>,
    pub first_color: Color,
    width: f32,
    metrics: TextMetrics,
    decorations: Option<Box<DecorationInfo>>,
    small_caps: bool,
    oblique: bool,
    skip_last: bool,
    natural: Box<[Cut]>,
}

#[derive(Clone, Debug)]
enum MarkerText {
    Plain(Rc<str>),
    /// LTR and RTL paragraphs can share a block under plaintext.
    Bidi(Box<[Box<[Run]>; 2]>),
}

#[derive(Clone, Debug)]
struct Run {
    text: Rc<str>,
    width: f32,
    offset: f32,
}

pub(crate) fn line_rtl(style: &ComputedStyle, index: usize, reversed: Option<&[usize]>) -> bool {
    (style.direction == Direction::Rtl) ^ reversed.is_some_and(|v| v.binary_search(&index).is_ok())
}

/// A custom marker is an independent paragraph with the base direction
/// of the line. The same run boundaries and overrides as ordinary inline
/// text keep a word's punctuation and combining marks on the right side.
fn marker_runs(text: &str, rtl: bool, style: &ComputedStyle, tm: TextMetrics, width: f32, measurer: &mut Measurer<'_>) -> Box<[Run]> {
    use crate::bidi::*;
    let chars: Vec<_> = text.chars().collect();
    let mut levels = resolve_levels(&chars, u8::from(rtl));
    reset_line_end(&chars, &mut levels, u8::from(rtl));
    let cs: Vec<_> = text.char_indices().collect();
    let cuts = run_cuts(&cs, &levels);
    let mut runs = Vec::new();
    let mut run_levels = Vec::new();
    let mut used = 0.0;
    for pair in cuts.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let end = cs.get(b).map_or(text.len(), |&(n, _)| n);
        let piece = &text[cs[a].0..end];
        let advance = if b == cs.len() {
            (width - used).max(0.0)
        } else {
            measurer.width(tm.font, tm.size, piece) + style.letter_spacing * rabbithole_gfx::font::letter_spaced_chars(piece) as f32
        };
        used += advance;
        runs.push(Run { text: Rc::from(shaping_text(piece, levels[a])), width: advance, offset: 0.0 });
        run_levels.push(levels[a]);
    }
    let mut x = 0.0;
    for i in visual_order(&run_levels) {
        runs[i].offset = x;
        x += runs[i].width;
    }
    runs.into_boxed_slice()
}

impl Layouter<'_> {
    /// Resolve the marker once, in the block's font even on ::first-line.
    pub(crate) fn overflow_marker(&mut self, style: &ComputedStyle, skip_last: bool, reversed: Option<Box<Vec<usize>>>) -> Marker {
        let text = match &style.text_overflow {
            TextOverflow::String(s) => {
                // A forced break in the anonymous marker never makes a line.
                let mut out = String::new();
                let mut space = false;
                for c in s.chars() {
                    if matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c' | '\u{85}' | '\u{2028}' | '\u{2029}') {
                        if !space || !style.white_space.collapses() { out.push(' '); }
                        space = true;
                    } else {
                        out.push(c);
                        space = false;
                    }
                }
                out
            }
            _ => "\u{2026}".to_string(),
        };
        let metrics = self.text_metrics(style);
        let width = self.measurer.width(metrics.font, metrics.size, &text)
            + style.letter_spacing * rabbithole_gfx::font::letter_spaced_chars(&text) as f32;
        let small_caps = style.font_variant_small_caps && style.font_synthesis_small_caps
            && !self.ctx.fonts.has_feature(metrics.font, *b"smcp");
        let oblique = self.synthetic_oblique(metrics.font, style);
        let decorations = (!style.applied_decorations.is_empty()).then(|| {
            let central = style.central_baseline();
            let shift = if central { (metrics.desc - metrics.asc) / 2.0 } else { 0.0 };
            let line_over_bottom = style.writing_mode == rabbithole_style::WritingMode::VerticalLr && !style.layout_transposed;
            self.fragment_decorations(style, metrics, shift, (central, line_over_bottom), (0.0, 0.0))
        });
        let text = if text.chars().nth(1).is_some() && (crate::bidi::needs_bidi(&text)
            || style.direction == Direction::Rtl || reversed.is_some()) {
            let mut runs = |rtl| marker_runs(&text, rtl, style, metrics, width, &mut self.measurer);
            MarkerText::Bidi(Box::new([runs(false), runs(true)]))
        } else {
            MarkerText::Plain(Rc::from(text))
        };
        let first_color = style.text_fill_color.unwrap_or(style.color);
        Marker { text, first_color, reversed, width, metrics, decorations, small_caps, oblique, skip_last, natural: Box::default() }
    }
}

/// A cut in an unscrolled line. The source remains shared with its
/// fragment. A line with no split run needs no retained data.
#[derive(Clone, Debug)]
struct Cut {
    source: Rc<str>,
    room: f32,
    width: f32,
    bytes: usize,
    line: usize,
    first: bool,
}

impl Marker {
    /// Measure static cuts once, with the layout's existing width cache.
    /// Subsequent scrolls can move the clip through any other run without
    /// invalidating the natural lines or modifying this table.
    pub(crate) fn prepare(&mut self, b: &LayoutBox, measurer: &mut Measurer<'_>) {
        let mut cuts = Vec::new();
        for (index, line) in b.lines.iter().enumerate() {
            let Some(e) = Ellipsis::new(b, line, index, self) else { continue };
            for f in &line.fragments {
                let FragmentKind::Text { text, .. } = &f.kind else { continue };
                let (lo, hi) = interval(f.rect, e.rtl);
                let first = std::ptr::eq(e.first, f);
                if hi <= e.limit + 0.01 || lo >= e.limit && !first { continue; }
                let room = e.limit - lo;
                let suffix = e.rtl != text.starts_with(RLO_CH);
                let body = if text.starts_with([RLO_CH, LRO_CH]) { &text[RLO_CH.len_utf8()..] } else { text };
                let (shown, width) = measure_cut(f, body, room, suffix, first, None, measurer);
                if cuts.is_empty() { cuts.reserve_exact(1); }
                cuts.push(Cut { source: text.clone(), room, width, bytes: shown.len(), line: index, first });
                break;
            }
        }
        self.natural = cuts.into_boxed_slice();
    }
}

fn measure_cut<'t>(f: &Fragment, body: &'t str, room: f32, suffix: bool, first: bool, hint: Option<&Cut>, measurer: &mut Measurer<'_>) -> (&'t str, f32) {
    let FragmentKind::Text { font, size, letter_spacing, word_spacing, .. } = &f.kind else { unreachable!() };
    fit(body, room, suffix, first, hint.map(|c| (c.bytes, c.width)), |s| {
        let mut w = measurer.width(*font, *size, s);
        if *letter_spacing != 0.0 { w += *letter_spacing * rabbithole_gfx::font::letter_spaced_chars(s) as f32; }
        if *word_spacing != 0.0 { w += *word_spacing * s.chars().filter(|c| is_word_separator(*c)).count() as f32; }
        w
    })
}

/// Signed coordinates increase toward the edge that clips the line.
/// The first character or atomic inline survives even when it alone
/// overflows. A marker with insufficient room is itself clipped.
pub(super) struct Ellipsis<'a> {
    marker: &'a Marker,
    natural: Option<&'a Cut>,
    first: &'a Fragment,
    rtl: bool,
    limit: f32,
    end: f32,
}

impl<'a> Ellipsis<'a> {
    pub(super) fn new(b: &'a LayoutBox, line: &'a LineBox, index: usize, marker: &'a Marker) -> Option<Self> {
        if marker.skip_last && b.lines.last().is_some_and(|last| std::ptr::eq(last, line)) {
            return None;
        }
        let rtl = line_rtl(&b.style, index, marker.reversed.as_deref().map(Vec::as_slice));
        // Floats can shorten the line. Its own box scrolls with the text,
        // so undo that translation only for the edge of the clip.
        let edge = if rtl { -line.rect.x - b.scroll_offset.0 } else { line.rect.right() + b.scroll_offset.0 };
        let mut start = f32::INFINITY;
        let mut first = None;
        let mut overflow = false;
        for f in &line.fragments {
            if matches!(f.kind, FragmentKind::InlineBox { .. }) { continue; }
            let (lo, hi) = interval(f.rect, rtl);
            if lo < start {
                start = lo;
                first = Some(f);
            }
            overflow |= hi > edge + 0.5;
        }
        if !overflow { return None; }
        let natural = marker.natural.binary_search_by_key(&index, |c| c.line).ok().map(|j| &marker.natural[j]);
        Some(Self { marker, natural, first: first?, rtl, limit: edge - marker.width, end: start })
    }

    /// Keep the original fragment for pointer hits and selection. Only a
    /// visual run that straddles the cut needs another text measurement.
    pub(super) fn text<'f>(&mut self, f: &'f Fragment, measurer: &mut Measurer<'_>) -> Option<(Rect, Cow<'f, str>, usize)> {
        let FragmentKind::Text { text, .. } = &f.kind else { return None };
        let (lo, hi) = interval(f.rect, self.rtl);
        if hi <= self.limit + 0.01 {
            self.end = self.end.max(hi);
            return Some((f.rect, Cow::Borrowed(text), 0));
        }
        let first = std::ptr::eq(self.first, f);
        if lo >= self.limit && !first { return None; }
        // Bidi layout splits runs, prefixing an override for the shaper.
        // On a line flowing the other way retain a suffix of the run.
        let prefix = text.starts_with([RLO_CH, LRO_CH]);
        let body = if prefix { &text[RLO_CH.len_utf8()..] } else { text };
        let suffix = self.rtl != text.starts_with(RLO_CH);
        let room = self.limit - lo;
        let hint = self.natural.filter(|cut| cut.first == first && Rc::ptr_eq(&cut.source, text));
        let (shown, width) = match hint {
            Some(cut) if cut.room == room => {
                let part = if suffix { &body[body.len() - cut.bytes..] } else { &body[..cut.bytes] };
                (part, cut.width)
            }
            _ => measure_cut(f, body, room, suffix, first, hint, measurer),
        };
        if shown.is_empty() { return None; }
        let visible = if prefix && suffix {
            Cow::Owned(format!("{}{shown}", &text[..RLO_CH.len_utf8()]))
        } else if prefix {
            Cow::Borrowed(&text[..RLO_CH.len_utf8() + shown.len()])
        } else {
            Cow::Borrowed(shown)
        };
        self.end = self.end.max(lo + width);
        let mut rect = f.rect;
        if self.rtl { rect.x = rect.right() - width; }
        rect.w = width;
        let removed = if suffix { body.len() - shown.len() } else { 0 };
        Some((rect, visible, removed))
    }

    pub(super) fn atomic(&mut self, f: &Fragment) -> bool {
        let (_, end) = interval(f.rect, self.rtl);
        if end > self.limit + 0.01 && !std::ptr::eq(self.first, f) {
            return false;
        }
        self.end = self.end.max(end);
        true
    }

    pub(super) fn paint(&self, b: &LayoutBox, line: &LineBox, flipped: bool, mut paint: impl FnMut(&Fragment)) {
        let m = self.marker;
        let s = &b.style;
        let tm = m.metrics;
        let x = if self.rtl { -self.end - m.width } else { self.end };
        // A central baseline stays centred after reflection. For an
        // alphabetic baseline mirror_reflected_lines mirrors the line
        // while keeping the fragment's own painted baseline.
        let baseline = line.baseline + if s.central_baseline() {
            (tm.asc - tm.desc) / 2.0
        } else if flipped {
            tm.asc - tm.desc
        } else {
            0.0
        };
        let color = if b.lines.first().is_some_and(|l| std::ptr::eq(line, l)) {
            m.first_color
        } else {
            s.text_fill_color.unwrap_or(s.color)
        };
        let mut emit = |text: &Rc<str>, x, width| paint(&Fragment {
            rect: Rect::new(x, baseline - tm.asc, width, tm.asc + tm.desc),
            baseline,
            node: b.node,
            inert: true,
            kind: FragmentKind::Text {
                text: text.clone(),
                src: NO_SRC,
                font: tm.font,
                size: tm.size,
                color,
                hidden: s.visibility == Visibility::Hidden,
                letter_spacing: s.letter_spacing,
                word_spacing: 0.0,
                shadows: {
                    let mut shadows: Box<[_]> = s.text_shadow.as_slice().into();
                    if color != s.text_fill_color.unwrap_or(s.color) {
                        shadows.iter_mut().filter(|v| v.color == s.color).for_each(|v| v.color = color);
                    }
                    shadows
                },
                stroke: crate::tree::GlyphStroke::for_style(s).map(Box::new),
                small_caps: m.small_caps,
                oblique: m.oblique,
                emphasis: None,
                decoration_info: m.decorations.clone(),
            },
        });
        match &m.text {
            MarkerText::Plain(text) => emit(text, x, m.width),
            MarkerText::Bidi(runs) => {
                for run in &runs[usize::from(self.rtl)] {
                    emit(&run.text, x + run.offset, run.width);
                }
            }
        }
    }
}

/// CSS highlights refer to the uncut run. Keep their visible bytes and
/// account for a shaper override retained in front of a suffix.
pub(super) fn clip_highlights(text: &str, removed: usize, ranges: &mut Vec<(usize, usize, usize)>) {
    let control = if text.starts_with([RLO_CH, LRO_CH]) { RLO_CH.len_utf8() } else { 0 };
    let at = |i: usize| {
        let b = i.saturating_sub(removed).min(text.len());
        if b <= control { 0 } else { b }
    };
    ranges.retain_mut(|(lo, hi, _)| {
        *lo = at(*lo);
        *hi = at(*hi);
        *lo < *hi
    });
}

fn interval(r: Rect, rtl: bool) -> (f32, f32) {
    if rtl { (-r.right(), -r.x) } else { (r.x, r.right()) }
}

/// Bracket the visible part first. This avoids shaping long hidden tails
/// in narrow columns, or every prefix when scrolled near the far edge.
fn fit(text: &str, available: f32, suffix: bool, keep_first: bool, hint: Option<(usize, f32)>, mut measure: impl FnMut(&str) -> f32) -> (&str, f32) {
    let edge = |n: usize| {
        let i = if suffix { text.len() - n } else { n };
        text.is_char_boundary(i) && (i == 0 || i == text.len()
            || !text[i..].chars().next().is_some_and(extends_cluster) && !text[..i].ends_with('\u{200D}'))
    };
    let part = |n: usize| if suffix { &text[text.len() - n..] } else { &text[..n] };
    let (mut lo, mut hi, mut width) = (0, text.len() + 1, 0.0);
    // When the clip moves, the same run's previous width is still exact.
    // Probe close to its old cut first. Every candidate, including the
    // next whole cluster, is checked with the actual font metrics.
    let mut guess = None;
    if let Some((bytes, w)) = hint.filter(|&(n, w)| n > 0 && w > 0.0 && w <= available + 0.01) {
        lo = bytes;
        width = w;
        guess = Some(((bytes as f32 * available / w) as usize).max(lo + 1).min(text.len()));
    }
    let mut step = if guess.is_some() { 1 } else { 4 };
    while lo + 1 < hi {
        let probe = if hi <= text.len() {
            lo + (hi - lo) / 2
        } else if let Some(estimated) = guess.take() {
            estimated
        } else {
            let n = (lo + step).min(text.len());
            step *= 2;
            n
        };
        let mut n = probe;
        while n < hi && !edge(n) { n += 1; }
        if n < hi {
            let w = measure(part(n));
            if w <= available + 0.01 {
                lo = n;
                width = w;
                continue;
            }
        }
        hi = probe;
    }
    if lo == 0 && keep_first && !text.is_empty() {
        lo = 1;
        while !edge(lo) { lo += 1; }
        width = measure(part(lo));
    }
    (part(lo), width)
}

#[test]
fn moving_the_clip_preserves_cluster_boundaries_and_variable_advances() {
    let atoms = ["a", "e\u{301}", "界", "👩\u{200d}💻", "W", "i", "b", "o\u{308}"];
    let text = atoms.concat();
    let measure = |s: &str| s.chars().map(|c| if c == 'i' { 1. } else { 7. }).sum::<f32>();
    for rtl in [false, true] {
        let part = |n: usize| if rtl { atoms[atoms.len()-n..].concat() } else { atoms[..n].concat() };
        for keep in [false, true] {
            for old in [1, 2, 5, 7] {
                let prior = part(old);
                let hint = Some((prior.len(), measure(&prior)));
                for available in 0..110 {
                    let available = available as f32;
                    let want = (usize::from(keep)..=atoms.len()).rev().find(|&n| measure(&part(n)) <= available).unwrap_or(1);
                    let expected = part(want);
                    let picked = fit(&text, available, rtl, keep, hint, measure);
                    assert_eq!(picked, (expected.as_str(), measure(&expected)), "{rtl}/{keep}/{old}/{available}");
                }
            }
        }
    }
}
