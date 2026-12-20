//! CSS text transformations shared by inline layout and SVG text.

use crate::{values, TextTransform, LANG_EL, LANG_LT, LANG_NL, LANG_TR};
use rabbithole_css::Token;

/// The case mapping and the additional flags of a text-transform value.
pub fn parse(comps: &[&[Token]]) -> Option<(TextTransform, u8)> {
    if comps.is_empty() { return None; }
    if let [c] = comps {
        if values::is_ident(c, "none") { return Some((TextTransform::None, 0)); }
        if values::is_ident(c, "math-auto") { return Some((TextTransform::None, 4)); }
    }
    let (mut case, mut extra) = (None, 0u8);
    for c in comps {
        match values::ident(c).as_deref() {
            Some("uppercase") if case.is_none() => case = Some(TextTransform::Uppercase),
            Some("lowercase") if case.is_none() => case = Some(TextTransform::Lowercase),
            Some("capitalize") if case.is_none() => case = Some(TextTransform::Capitalize),
            Some("full-width") if extra & 1 == 0 => extra |= 1,
            Some("full-size-kana") if extra & 2 == 0 => extra |= 2,
            _ => return None,
        }
    }
    Some((case.unwrap_or(TextTransform::None), extra))
}

/// Transform a source run for measurement, shaping and painting.
/// A run starting in the middle of a word continues its capitalization.
pub fn apply(text: &str, case: TextTransform, extra: u8, language: u8, mid_word: bool) -> String {
    if extra & 4 != 0 {
        return math_auto(text);
    }
    if mid_word && case == TextTransform::Capitalize {
        let mut out = transform_lang_from(text, TextTransform::Capitalize, language, false);
        if extra & 1 != 0 {
            out = out.chars().map(full_width).collect();
        }
        if extra & 2 != 0 {
            out = out.chars().map(full_size_kana).collect();
        }
        return out;
    }
    let mut out = match (case, language) {
        (TextTransform::None, _) => text.to_string(),
        (TextTransform::Uppercase, LANG_TR) => text.chars().map(|c| if c == 'i' { "\u{130}".to_string() } else { c.to_uppercase().collect() }).collect(),
        (TextTransform::Uppercase, LANG_EL) => greek_upper(text),
        (TextTransform::Uppercase, LANG_LT) => lithuanian_upper(text),
        (TextTransform::Lowercase, LANG_LT) => lithuanian_lower(text),
        (TextTransform::Lowercase, LANG_TR) => text
            .chars()
            .map(|c| match c {
                'I' => "\u{131}".to_string(),
                '\u{130}' => "i".to_string(),
                c => c.to_lowercase().collect(),
            })
            .collect(),
        (t, lang) => transform_lang(text, t, lang),
    };
    if extra & 1 != 0 {
        out = out.chars().map(full_width).collect();
    }
    if extra & 2 != 0 {
        out = out.chars().map(full_size_kana).collect();
    }
    out
}

/// Lithuanian lowercase (SpecialCasing): an accented capital I keeps the
/// dot of the lowercase i, which the accent would otherwise hide.
fn lithuanian_lower(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{CC}' => out.push_str("i\u{307}\u{300}"),
            '\u{CD}' => out.push_str("i\u{307}\u{301}"),
            '\u{128}' => out.push_str("i\u{307}\u{303}"),
            'I' | 'J' | '\u{12E}' => {
                out.extend(c.to_lowercase());
                if matches!(chars.peek(), Some('\u{300}' | '\u{301}' | '\u{303}')) {
                    out.push('\u{307}');
                }
            }
            c => out.extend(c.to_lowercase()),
        }
    }
    out
}

/// Lithuanian uppercase: the dot above a soft-dotted letter (i, j, į) is
/// dropped.
fn lithuanian_upper(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut soft_dotted = false;
    for c in text.chars() {
        if c == '\u{307}' && soft_dotted {
            continue;
        }
        soft_dotted = matches!(c, 'i' | 'j' | '\u{12F}');
        out.extend(c.to_uppercase());
    }
    out
}

/// `text-transform: math-auto`: a lone character in its italic
/// mathematical form (MathML Core §3.2.1.1).
fn math_auto(text: &str) -> String {
    let mut chars = text.trim().chars();
    let (Some(c), None) = (chars.next(), chars.next()) else { return text.to_string() };
    let to = match c as u32 {
        0x68 => 0x210E,
        u @ 0x41..=0x5A => 0x1D434 + (u - 0x41),
        u @ 0x61..=0x7A => 0x1D44E + (u - 0x61),
        0x131 => 0x1D6A4,
        0x237 => 0x1D6A5,
        u @ 0x391..=0x3A1 => 0x1D6E2 + (u - 0x391),
        0x3F4 => 0x1D6F3,
        u @ 0x3A3..=0x3A9 => 0x1D6F4 + (u - 0x3A3),
        0x2207 => 0x1D6FB,
        u @ 0x3B1..=0x3C9 => 0x1D6FC + (u - 0x3B1),
        0x2202 => 0x1D715,
        0x3F5 => 0x1D716,
        0x3D1 => 0x1D717,
        0x3F0 => 0x1D718,
        0x3D5 => 0x1D719,
        0x3F1 => 0x1D71A,
        0x3D6 => 0x1D71B,
        _ => return text.to_string(),
    };
    let Some(t) = char::from_u32(to) else { return text.to_string() };
    text.replacen(c, &t.to_string(), 1)
}

fn transform_lang(text: &str, t: TextTransform, lang: u8) -> String {
    transform_lang_from(text, t, lang, true)
}

fn transform_lang_from(text: &str, t: TextTransform, lang: u8, word_start: bool) -> String {
    match t {
        TextTransform::None => text.to_string(),
        TextTransform::Uppercase => text.to_uppercase(),
        TextTransform::Lowercase => text.to_lowercase(),
        TextTransform::Capitalize => {
            // The first typographic letter unit of each word in titlecase
            // (punctuation before it is skipped).
            let mut out = String::with_capacity(text.len());
            let mut at_word_start = word_start;
            let mut chars = text.chars().peekable();
            while let Some(ch) = chars.next() {
                if ch.is_whitespace() {
                    at_word_start = true;
                    out.push(ch);
                } else if at_word_start && ch.is_alphabetic() {
                    at_word_start = false;
                    match (lang, ch) {
                        (LANG_TR, 'i') => out.push('\u{130}'),
                        // Dutch: the IJ digraph capitalizes as a whole.
                        (LANG_NL, 'i' | 'I') if matches!(chars.peek(), Some('j' | 'J')) => {
                            chars.next();
                            out.push_str("IJ");
                        }
                        _ => titlecase(ch, &mut out),
                    }
                } else {
                    if ch.is_alphanumeric() {
                        at_word_start = false;
                    }
                    out.push(ch);
                }
            }
            out
        }
    }
}

/// The titlecase form of `c` (digraphs and ligatures differ from the
/// uppercase).
fn titlecase(c: char, out: &mut String) {
    match c {
        '\u{1C4}'..='\u{1C6}' => out.push('\u{1C5}'),
        '\u{1C7}'..='\u{1C9}' => out.push('\u{1C8}'),
        '\u{1CA}'..='\u{1CC}' => out.push('\u{1CB}'),
        '\u{1F1}'..='\u{1F3}' => out.push('\u{1F2}'),
        'ß' => out.push_str("Ss"),
        '\u{FB00}' => out.push_str("Ff"),
        '\u{FB01}' => out.push_str("Fi"),
        '\u{FB02}' => out.push_str("Fl"),
        '\u{FB03}' => out.push_str("Ffi"),
        '\u{FB04}' => out.push_str("Ffl"),
        '\u{FB05}' | '\u{FB06}' => out.push_str("St"),
        // Greek with ypogegrammeni: titlecase keeps it as prosgegrammeni.
        '\u{1F80}'..='\u{1FAF}' => out.push(char::from_u32((c as u32 & !0xF) | 0x8 | (c as u32 & 0x7)).unwrap_or(c)),
        '\u{1FB3}' | '\u{1FC3}' | '\u{1FF3}' => out.push(char::from_u32(c as u32 + 9).unwrap_or(c)),
        _ => out.extend(c.to_uppercase()),
    }
}

/// Greek uppercase (as in Greek typography): accents are dropped, a
/// dialytika stays; an accented vowel followed by ι / υ marks it with a
/// dialytika; the disjunctive ή keeps its accent.
fn greek_upper(text: &str) -> String {
    // (base uppercase, had an accent, had a dialytika)
    fn strip(c: char) -> Option<(char, bool, bool)> {
        Some(match c {
            'ά' | 'Ά' => ('Α', true, false),
            'έ' | 'Έ' => ('Ε', true, false),
            'ή' | 'Ή' => ('Η', true, false),
            'ί' | 'Ί' => ('Ι', true, false),
            'ό' | 'Ό' => ('Ο', true, false),
            'ύ' | 'Ύ' => ('Υ', true, false),
            'ώ' | 'Ώ' => ('Ω', true, false),
            'ΐ' => ('Ϊ', true, true),
            'ΰ' => ('Ϋ', true, true),
            'ϊ' | 'Ϊ' => ('Ϊ', false, true),
            'ϋ' | 'Ϋ' => ('Ϋ', false, true),
            _ => return None,
        })
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // A word that is a lone ή keeps its tonos.
        let lone = |k: usize| k >= chars.len() || !chars[k].is_alphabetic();
        if (c == 'ή' || c == 'Ή') && (i == 0 || !chars[i - 1].is_alphabetic()) && lone(i + 1) {
            out.push('Ή');
            i += 1;
            continue;
        }
        if c == '\u{301}' || c == '\u{300}' || c == '\u{342}' {
            i += 1;
            continue;
        }
        match strip(c) {
            Some((base, accent, _)) => {
                out.push(base);
                // ά ι → ΑΪ: the accent showed the vowels are apart.
                if accent && matches!(base, 'Α' | 'Ε' | 'Ο' | 'Υ') {
                    if let Some(&n) = chars.get(i + 1) {
                        if matches!(n, 'ι' | 'Ι') {
                            out.push('Ϊ');
                            i += 2;
                            continue;
                        }
                        if matches!(n, 'υ' | 'Υ') && base != 'Υ' {
                            out.push('Ϋ');
                            i += 2;
                            continue;
                        }
                    }
                }
            }
            None => out.extend(c.to_uppercase()),
        }
        i += 1;
    }
    out
}

/// `full-width`: the fullwidth form of ASCII and halfwidth characters.
fn full_width(c: char) -> char {
    let u = c as u32;
    // (Spaces become U+3000 after white space collapsing.)
    let m = match u {
        0x21..=0x7E => u - 0x21 + 0xFF01,
        0xA2 => 0xFFE0,
        0xA3 => 0xFFE1,
        0xAC => 0xFFE2,
        0xAF => 0xFFE3,
        0xA6 => 0xFFE4,
        0xA5 => 0xFFE5,
        0x20A9 => 0xFFE6,
        0xFF61 => 0x3002,
        0xFF62 => 0x300C,
        0xFF63 => 0x300D,
        0xFF64 => 0x3001,
        0xFF65..=0xFF9F => {
            const KANA: [u16; 59] = [
                0x30FB, 0x30F2, 0x30A1, 0x30A3, 0x30A5, 0x30A7, 0x30A9, 0x30E3, 0x30E5, 0x30E7, 0x30C3, 0x30FC, 0x30A2, 0x30A4, 0x30A6, 0x30A8, 0x30AA, 0x30AB, 0x30AD, 0x30AF,
                0x30B1, 0x30B3, 0x30B5, 0x30B7, 0x30B9, 0x30BB, 0x30BD, 0x30BF, 0x30C1, 0x30C4, 0x30C6, 0x30C8, 0x30CA, 0x30CB, 0x30CC, 0x30CD, 0x30CE, 0x30CF, 0x30D2, 0x30D5,
                0x30D8, 0x30DB, 0x30DE, 0x30DF, 0x30E0, 0x30E1, 0x30E2, 0x30E4, 0x30E6, 0x30E8, 0x30E9, 0x30EA, 0x30EB, 0x30EC, 0x30ED, 0x30EF, 0x30F3, 0x3099, 0x309A,
            ];
            KANA[(u - 0xFF65) as usize] as u32
        }
        0xFFE8 => 0x2502,
        0xFFE9 => 0x2190,
        0xFFEA => 0x2191,
        0xFFEB => 0x2192,
        0xFFEC => 0x2193,
        0xFFED => 0x25A0,
        0xFFEE => 0x25CB,
        _ => u,
    };
    char::from_u32(m).unwrap_or(c)
}

/// `full-size-kana`: small kana to their full-size forms.
fn full_size_kana(c: char) -> char {
    let m = match c as u32 {
        u @ (0x3041 | 0x3043 | 0x3045 | 0x3047 | 0x3049 | 0x3063 | 0x3083 | 0x3085 | 0x3087 | 0x308E) => u + 1,
        u @ (0x30A1 | 0x30A3 | 0x30A5 | 0x30A7 | 0x30A9 | 0x30C3 | 0x30E3 | 0x30E5 | 0x30E7 | 0x30EE) => u + 1,
        0x3095 => 0x304B,
        0x3096 => 0x3051,
        0x30F5 => 0x30AB,
        0x30F6 => 0x30B1,
        u @ 0x31F0..=0x31FF => [0x30AF, 0x30B7, 0x30B9, 0x30C8, 0x30CC, 0x30CF, 0x30D2, 0x30D5, 0x30D8, 0x30DB, 0x30E0, 0x30E9, 0x30EA, 0x30EB, 0x30EC, 0x30ED][(u - 0x31F0) as usize],
        u @ 0xFF67..=0xFF6B => u + 10,
        0xFF6C => 0xFF94,
        0xFF6D => 0xFF95,
        0xFF6E => 0xFF96,
        0xFF6F => 0xFF82,
        0x1B132 => 0x3053,
        0x1B150 => 0x3090,
        0x1B151 => 0x3091,
        0x1B152 => 0x3092,
        0x1B155 => 0x30B3,
        0x1B164 => 0x30F0,
        0x1B165 => 0x30F1,
        0x1B166 => 0x30F2,
        0x1B167 => 0x30F3,
        u => u,
    };
    char::from_u32(m).unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lithuanian_case_mapping_keeps_the_dot() {
        assert_eq!(lithuanian_lower("\u{CC}"), "i\u{307}\u{300}");
        assert_eq!(lithuanian_lower("I\u{300}"), "i\u{307}\u{300}");
        assert_eq!(lithuanian_lower("Ix"), "ix");
        assert_eq!(lithuanian_upper("i\u{307}\u{300}"), "I\u{300}");
        assert_eq!(lithuanian_upper("x\u{307}"), "X\u{307}");
    }
}
