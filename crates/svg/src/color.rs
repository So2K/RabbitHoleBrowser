//! SVG presentation attributes use the same color grammar as CSS declarations.

use rabbithole_gfx::Color;
use rabbithole_style::values;
pub use rabbithole_style::values::{named_color, ColorValue as ColorSpec};

/// Parse a color string. Returns None for 'none', 'url(...)' or garbage.
pub fn parse_color(s: &str) -> Option<ColorSpec> {
    let s = s.trim();
    // Avoid tokenizing the most common single-token paints.
    if let Some(hex) = s.strip_prefix('#') {
        return values::hex_color(hex).map(ColorSpec::Color);
    }
    if s.eq_ignore_ascii_case("currentcolor") {
        return Some(ColorSpec::CurrentColor);
    }
    if s.eq_ignore_ascii_case("transparent") {
        return Some(ColorSpec::Color(Color::TRANSPARENT));
    }
    if s.bytes().all(|b| b.is_ascii_alphabetic()) {
        if let Some(c) = named_color(&s.to_ascii_lowercase()) {
            return Some(ColorSpec::Color(c));
        }
    }
    values::parse_color(&rabbithole_css::Tokenizer::tokenize(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_colors() {
        assert_eq!(parse_color("red"), Some(ColorSpec::Color(Color::rgb(255, 0, 0))));
        assert_eq!(parse_color("#ABC"), Some(ColorSpec::Color(Color::rgb(0xaa, 0xbb, 0xcc))));
        assert_eq!(parse_color("#11223380"), Some(ColorSpec::Color(Color::rgba(0x11, 0x22, 0x33, 0x80))));
        assert_eq!(parse_color("rgb(1, 2, 3)"), Some(ColorSpec::Color(Color::rgb(1, 2, 3))));
        assert_eq!(parse_color("rgba(1 2 3 / 50%)"), Some(ColorSpec::Color(Color::rgba(1, 2, 3, 128))));
        assert_eq!(parse_color("hsl(120, 100%, 50%)"), Some(ColorSpec::Color(Color::rgb(0, 255, 0))));
        assert_eq!(parse_color("currentColor"), Some(ColorSpec::CurrentColor));
        assert_eq!(parse_color("none"), None);
        assert_eq!(parse_color("url(#g)"), None);
        assert_eq!(parse_color("ReBeccAPurple"), named_color("rebeccapurple").map(ColorSpec::Color));
        assert_eq!(parse_color("hwb(120 0% 0%)"), Some(ColorSpec::Color(Color::rgb(0, 255, 0))));
        assert_eq!(parse_color("color(srgb 0 0 1)"), Some(ColorSpec::Color(Color::rgb(0, 0, 255))));
        assert_eq!(parse_color("oklab(0 0 0)"), Some(ColorSpec::Color(Color::rgb(0, 0, 0))));
        assert_eq!(parse_color("color(srgb 0 0 1) red"), None);
        assert_eq!(parse_color("color(unknown 0 0 1)"), None);
    }
}
