//! CSS Text 4 §8.6. Fullwidth punctuation uses the font's alternate half
//! metrics. Keep source strings intact for selection and line breaking.

use crate::tree::InlineItem;
use rabbithole_style::{ComputedStyle, LANG_ZH, LANG_ZH_HANT};
use std::rc::Rc;
use unicode_properties::{GeneralCategory, UnicodeGeneralCategory};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class { Open, Close, Middle, IdeographicSpace, NarrowOpen, NarrowClose, Other }
use Class::*;

fn class(c: char, lang: u8) -> Class {
    match c {
        '\u{3000}' => IdeographicSpace,
        '‘' | '“' => Open,
        '’' | '”' => Close,
        '·' | '‧' | '・' => Middle,
        '：' | '；' => if lang == LANG_ZH { Close } else { Middle },
        '、' | '。' | '，' | '．' => if lang == LANG_ZH_HANT { Middle } else { Close },
        _ => {
            let full = matches!(c as u32, 0x3000..=0x303f | 0xff01..=0xff60);
            match c.general_category() {
                GeneralCategory::OpenPunctuation => if full { Open } else { NarrowOpen },
                GeneralCategory::ClosePunctuation => if full { Close } else { NarrowClose },
                _ => Other,
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Mark {
    class: Class,
    size: f32,
    item: usize,
    start: usize,
    end: usize,
    enabled: bool,
    trim: bool,
    trim_end: bool,
    trim_start: bool,
}

impl Mark {
    fn adjacent(&mut self, next: &mut Self) {
        if self.class == Close && (matches!(next.class, Close | Middle | IdeographicSpace | NarrowClose)
            || next.class == Open && next.size > self.size) {
            self.trim = true;
        }
        if next.class == Open && (matches!(self.class, Open | Middle | IdeographicSpace | NarrowOpen)
            || self.class == Close && self.size >= next.size) {
            next.trim = true;
        }
    }

    fn emit(self, line_end: bool, out: &mut Vec<(usize, usize, usize, (bool, bool))>) {
        if !self.enabled { return; }
        let pair = self.trim || line_end && self.trim_end && self.class == Close;
        let start = if self.class == Open { self.trim_start } else { pair };
        if !pair && !start { return; }
        if pair == start {
            if let Some((item, _, end, flags)) = out.last_mut() {
                if *item == self.item && *end == self.start && *flags == (pair, start) {
                    *end = self.end;
                    return;
                }
            }
        }
        out.push((self.item, self.start, self.end, (pair, start)));
    }
}

fn spans(items: &[InlineItem]) -> Vec<(usize, usize, usize, (bool, bool))> {
    let mut previous: Option<Mark> = None;
    let mut out = Vec::new();
    let mut start = true;
    for (item, it) in items.iter().enumerate() {
        let InlineItem::Text { text, style, .. } = it else {
            // Inline decorations do not interrupt adjacency. Atomic
            // inlines do. Out-of-flow boxes take up no inline space.
            match it {
                InlineItem::Open { .. } | InlineItem::Close | InlineItem::Absolute(_) | InlineItem::Float(_) => {}
                _ => {
                    start = matches!(it, InlineItem::Break | InlineItem::ClearBreak(_));
                    if let Some(p) = previous.take() { p.emit(start, &mut out); }
                }
            }
            continue;
        };
        let mode = rabbithole_style::props::keyword_props::declared(style, "text-spacing-trim").unwrap_or("normal");
        let enabled = mode != "space-all" && !style.font_features.as_ref().is_some_and(|f| {
            f.settings.iter().chain(&f.east_asian).any(|(tag, _)| matches!(tag, b"halt" | b"vhal" | b"palt" | b"vpal" | b"chws" | b"vchw" | b"hwid"))
        });
        for (byte, c) in text.char_indices() {
            if let Some(mark) = &mut previous {
                if mark.item == item && crate::inline::extends_cluster(c) {
                    mark.end = byte + c.len_utf8();
                    continue;
                }
            }
            let class = class(c, style.lang);
            let trim_start = class == Open && (matches!(mode, "trim-start" | "trim-both" | "trim-all")
                || mode == "space-first" && !start);
            let mut here = Mark {
                class, size: style.font_size, item, start: byte, end: byte + c.len_utf8(), enabled,
                trim: mode == "trim-all" && matches!(class, Open | Close | Middle)
                    || start && trim_start,
                trim_start,
                trim_end: mode == "trim-both",
            };
            if let Some(mut p) = previous.take() {
                p.adjacent(&mut here);
                p.emit(false, &mut out);
            }
            previous = Some(here);
            start = false;
        }
    }
    if let Some(p) = previous { p.emit(true, &mut out); }
    out
}

/// Split only affected items. The same font feature choices feed intrinsic
/// measurement, line layout, painting, and DOM range geometry. In particular
/// a face without half metrics retains its original advance.
pub(crate) fn apply(items: &mut Vec<InlineItem>) {
    if !items.iter().any(|it| matches!(it, InlineItem::Text { text, .. } if !text.is_ascii())) { return; }
    let changes = spans(items);
    if changes.is_empty() { return; }
    let mut out = Vec::with_capacity(items.len() + changes.len());
    let mut changes = changes.into_iter().peekable();
    for (index, item) in std::mem::take(items).into_iter().enumerate() {
        if !changes.peek().is_some_and(|c| c.0 == index) {
            out.push(item);
            continue;
        }
        let InlineItem::Text { text, style, node, elem } = item else { unreachable!() };
        let mut push = |part: &str, st: &Rc<ComputedStyle>| {
            if !part.is_empty() {
                out.push(InlineItem::Text { text: Rc::from(part), style: st.clone(), node, elem });
            }
        };
        let mut variants: [Option<Rc<ComputedStyle>>; 3] = [None, None, None];
        let mut pos = 0;
        while changes.peek().is_some_and(|c| c.0 == index) {
            let (_, start, end, flags) = changes.next().unwrap();
            let slot = match flags { (true, true) => 0, (true, false) => 1, _ => 2 };
            let trimmed = variants[slot].get_or_insert_with(|| {
                let mut trimmed = (*style).clone();
                let mut features = trimmed.font_features.as_deref().cloned().unwrap_or_default();
                features.punctuation_trim = Some(flags);
                trimmed.font_features = Some(Rc::new(features));
                Rc::new(trimmed)
            });
            push(&text[pos..start], &style);
            push(&text[start..end], trimmed);
            pos = end;
        }
        push(&text[pos..], &style);
    }
    *items = out;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(s: &str, size: f32) -> InlineItem {
        let mut style = ComputedStyle::initial();
        style.font_size = size;
        InlineItem::Text { text: Rc::from(s), style: Rc::new(style), node: Some(11), elem: None }
    }

    #[test]
    fn neighbouring_punctuation_trims_on_the_correct_side() {
        for (text, start) in [("》》", 0), ("」・", 0), ("）（", 3), ("・（", 3), ("（（", 3), ("　「", 3)] {
            assert_eq!(spans(&[run(text, 20.)]), vec![(0, start, start + 3, (true, start == 0))], "{text}");
        }
        for text in ["（）", "・）", "） （", "　・", "・　", "（　", "）国", "国（"] {
            assert!(spans(&[run(text, 20.)]).is_empty(), "{text}");
        }
    }

    #[test]
    fn crossing_inline_boundaries_uses_both_font_sizes_and_preserves_source() {
        let mut items = vec![run("国）", 16.), InlineItem::Close, run("（国", 24.)];
        assert_eq!(spans(&items), vec![(0, 3, 6, (true, true))]);
        apply(&mut items);
        assert!(matches!(&items[1], InlineItem::Text { text, style, node: Some(11), .. }
            if &**text == "）" && style.font_features.as_ref().unwrap().punctuation_trim == Some((true, true))));
        assert!(spans(&[run("）", 16.), InlineItem::Break, run("（", 24.)]).is_empty());
        assert_eq!(class('。', LANG_ZH_HANT), Middle);
        assert_eq!(class('。', LANG_ZH), Close);
    }
}
