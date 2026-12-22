//! Colour themes of the interface: a few seed colours each, from which the
//! whole palette follows, plus an optional accent and the moving background
//! of the start page.

use std::sync::RwLock;

use rabbithole_engine::gfx::{Color, Family, FontContext, FontId};

use super::chrome::{Palette, DARK, LIGHT};

/// The seeds of a theme (0xRRGGBB).
#[derive(Debug, PartialEq)]
pub struct Theme {
    pub id: &'static str,
    pub name: &'static str,
    pub light: bool,
    bg: u32,
    panel: u32,
    card: u32,
    text: u32,
    muted: u32,
    accent: u32,
    /// Second colour of the background.
    accent2: u32,
    backdrop: Backdrop,
}

/// What moves behind the start page (see `layer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backdrop {
    None,
    Orbit,
    Flower,
    Dots,
}

impl Backdrop {
    pub const ALL: [(&'static str, &'static str, Backdrop); 4] =
        [("none", "Plain", Backdrop::None), ("orbit", "Orbits", Backdrop::Orbit), ("flower", "Flower of life", Backdrop::Flower), ("dots", "Dots", Backdrop::Dots)];
}

const fn t(id: &'static str, name: &'static str, light: bool, c: [u32; 7], backdrop: Backdrop) -> Theme {
    Theme { id, name, light, bg: c[0], panel: c[1], card: c[2], text: c[3], muted: c[4], accent: c[5], accent2: c[6], backdrop }
}

/// The themes besides the plain light and dark ones.
pub const THEMES: &[Theme] = &[
    t("temple", "Temple", false, [0x1e1d1b, 0x252422, 0x3a3733, 0xece7de, 0x8f897f, 0xd9805f, 0xf0c08a], Backdrop::Orbit),
    t("temple-paper", "Temple Paper", true, [0xf4efe6, 0xede6da, 0xfbf8f3, 0x2a2824, 0x8c857a, 0xc2603e, 0x8e5834], Backdrop::Orbit),
    t("onyx", "Onyx", false, [0x070707, 0x0e0e0e, 0x212121, 0xf0eeea, 0x96938e, 0xe6ddcf, 0xd9805f], Backdrop::Flower),
    t("fluxtube", "FluxTube", false, [0x0e0e11, 0x151519, 0x26262e, 0xf2f2f4, 0xa6a6b2, 0xff3355, 0x7b61ff], Backdrop::Dots),
    t("fluxcord", "FluxCord", false, [0x0c0d10, 0x121318, 0x242733, 0xf3f4f6, 0x9ca3af, 0x6e79f7, 0x38bdf8], Backdrop::Flower),
    t("ultra", "Ultra", false, [0x191919, 0x202020, 0x343434, 0xffffff, 0x9a9a9a, 0x60cdff, 0x4ed6a0], Backdrop::Orbit),
];

/// Accents offered on top of any theme.
pub const ACCENTS: &[(&str, &str, u32)] = &[
    ("red", "Red", 0xff3b4e),
    ("orange", "Orange", 0xff8a1f),
    ("yellow", "Yellow", 0xffc400),
    ("lime", "Lime", 0xb4e82e),
    ("green", "Green", 0x2bd576),
    ("teal", "Teal", 0x1ec9b4),
    ("sky", "Sky blue", 0x3ea6ff),
    ("blue", "Blue", 0x4f7dff),
    ("violet", "Violet", 0x9b7cff),
    ("pink", "Pink", 0xff5fa2),
    ("white", "White", 0xf2f2f2),
];

pub fn find(id: &str) -> Option<&'static Theme> {
    THEMES.iter().find(|t| t.id == id)
}

fn rgb(c: u32) -> Color {
    Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

fn mix(a: Color, b: Color, k: f32) -> Color {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * k).round() as u8;
    Color::rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

fn luminance(c: Color) -> f32 {
    let f = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
}

fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `c`, moved towards `text` until it reads on all of `surfaces`.
fn readable(c: Color, text: Color, surfaces: &[Color]) -> Color {
    let ok = |c: Color| surfaces.iter().all(|s| contrast(c, *s) >= 4.5);
    (0..=20).map(|i| mix(c, text, i as f32 / 20.0)).find(|c| ok(*c)).unwrap_or(text)
}

fn on(accent: Color) -> Color {
    if contrast(accent, Color::WHITE) >= 4.5 { Color::WHITE } else { Color::rgb(0x0b, 0x0b, 0x0d) }
}

fn with_accent(mut p: Palette, accent: u32) -> Palette {
    let a = readable(rgb(accent), p.text, &[p.chrome_bg, p.tab_bg, p.menu_bg, p.page_bg, p.panel_bg, p.field_bg]);
    p.accent = a;
    p.on_accent = on(a);
    p.selection = a.with_alpha(80);
    p.input_fg = a;
    p.result_fg = a;
    p.notice_bg = mix(p.panel_bg, a, 0.14);
    p
}

impl Theme {
    fn palette(&self) -> Palette {
        let base = if self.light { LIGHT } else { DARK };
        let [bg, panel, card, text] = [self.bg, self.panel, self.card, self.text].map(rgb);
        // The tab strip and the toolbar are one surface; the active tab is a
        // card on it and the address field is sunk into it.
        let bar = panel;
        let tab = if self.light { card } else { mix(panel, card, 0.75) };
        let field = if self.light { card } else { bg };
        let menu = if self.light { card } else { mix(panel, card, 0.4) };
        let surfaces = [bg, bar, tab, field, menu];
        let p = Palette {
            chrome_bg: bar,
            tab_bar_bg: bar,
            tab_bg: tab,
            tab_hover_bg: mix(panel, text, 0.06),
            separator: mix(bar, text, 0.1),
            text,
            text_muted: readable(rgb(self.muted), text, &surfaces),
            text_disabled: mix(bar, text, 0.38),
            hover_bg: text.with_alpha(20),
            field_bg: field,
            field_border: mix(card, text, 0.2),
            scroll_thumb: text.with_alpha(100),
            menu_bg: menu,
            page_bg: bg,
            panel_bg: if self.light { card } else { mix(panel, card, 0.25) },
            row_alt: if self.light { panel } else { mix(panel, card, 0.6) },
            secure: readable(base.secure, text, &surfaces),
            insecure: readable(base.insecure, text, &surfaces),
            toast_bg: text,
            toast_fg: bg,
            ..base
        };
        with_accent(p, self.accent)
    }
}

/// What the interface is painted with now.
#[derive(Clone, Copy)]
pub struct Look {
    pub palette: &'static Palette,
    pub dark: bool,
    pub backdrop: Backdrop,
    accent2: Color,
}

static LOOK: RwLock<Look> = RwLock::new(Look { palette: &LIGHT, dark: false, backdrop: Backdrop::None, accent2: LIGHT.accent });

/// The moving background in the current colours, if there is one.
#[cfg(windows)]
pub fn scene(scale: f32) -> Option<super::layer::Scene> {
    let l = look();
    let (kind, strength) = match l.backdrop {
        Backdrop::None => return None,
        Backdrop::Orbit => (0, 1.35),
        Backdrop::Flower => (1, 1.25),
        Backdrop::Dots => (2, 1.0),
    };
    // Thin lines need more weight on paper.
    let strength = if l.dark { strength } else { strength * 1.15 };
    Some(super::layer::Scene { kind, ground: l.palette.page_bg, ink: l.palette.accent, spark: l.accent2, strength, scale })
}

pub fn look() -> Look {
    *LOOK.read().unwrap_or_else(|e| e.into_inner())
}

/// The palette and background of a theme (`None`: plain light or dark) with
/// the accent and background chosen by id ("" leaves the theme's own).
fn compose(theme: Option<&Theme>, dark: bool, accent: &str, backdrop: &str) -> (Palette, bool, Backdrop, Color) {
    let accent = ACCENTS.iter().find(|a| a.0 == accent).map(|a| a.2);
    let mut p = theme.map(Theme::palette).unwrap_or(if dark { DARK } else { LIGHT });
    if let Some(a) = accent {
        p = with_accent(p, a);
    }
    let own = theme.map(|t| t.backdrop).unwrap_or(Backdrop::Orbit);
    let backdrop = Backdrop::ALL.iter().find(|x| x.0 == backdrop).map(|x| x.2).unwrap_or(own);
    let second = theme.filter(|_| accent.is_none()).map(|t| rgb(t.accent2)).unwrap_or(p.accent);
    (p, theme.map(|t| !t.light).unwrap_or(dark), backdrop, second)
}

/// Paint the interface with these from now on.
pub fn apply(theme: Option<&Theme>, dark: bool, accent: &str, backdrop: &str) {
    let (palette, dark, backdrop, accent2) = compose(theme, dark, accent, backdrop);
    let mut look = LOOK.write().unwrap_or_else(|e| e.into_inner());
    // A palette lives on after the change: painting code holds references.
    // It is small and only made when the user picks another one.
    let palette = if *look.palette == palette { look.palette } else { Box::leak(Box::new(palette)) };
    *look = Look { palette, dark, backdrop, accent2 };
}

/// Interface font families offered first, when installed; any other
/// installed family can be picked from the list.
const FONTS: &[&str] = &[
    "CrazySupply", "CrazySupply Mono", "CrazyStylo", "Ubuntu", "Rubik Bubbles", "Fredoka", "Comfortaa", "Baloo 2", "Nunito", "Rubik", "Balsamiq Sans", "Shantell Sans",
    "PP Supply Sans", "Montserrat", "Quicksand", "Poppins", "JetBrains Mono", "Martian Mono", "Cascadia Code", "Bahnschrift", "Segoe UI", "Comic Sans MS", "Segoe Print", "Ink Free",
];

const UI_FAMILY: &str = "RabbitHole UI";

static FONT: RwLock<String> = RwLock::new(String::new());

/// The interface faces, regular and bold: `family` when it is installed,
/// otherwise the brand face (Inter), and DejaVu if that cannot load.
pub fn use_font(fonts: &FontContext, family: &str) -> (FontId, FontId) {
    let family = if !family.is_empty() && fonts.select_exact_family(family, 400, false).is_some() { family } else { "" };
    *FONT.write().unwrap_or_else(|e| e.into_inner()) = family.to_string();
    let face = |weight: u16| {
        let own = (!family.is_empty()).then(|| fonts.select_exact_family(family, weight, false)).flatten();
        own.unwrap_or_else(|| {
            let f = fonts.select_ui(weight);
            if fonts.is_face_available(f) { f } else { fonts.select(Family::Sans, weight, false) }
        })
    };
    (face(400), face(700))
}

/// Installed families that can show an interface, sorted.
pub fn installed_fonts(fonts: &FontContext) -> Vec<String> {
    const SYMBOLS: [&str; 9] = ["mdl2", "icons", "symbol", "webdings", "wingdings", "marlett", "emoji", "rabbithole", "historic"];
    let ok = |n: &str| {
        let l = n.to_lowercase();
        !n.is_empty() && !SYMBOLS.iter().any(|s| l.contains(s)) && crate::settings::Settings::default().set("ui_font", n)
    };
    let mut out: Vec<String> = fonts.faces().into_iter().map(|f| f.family).filter(|n| ok(n)).collect();
    out.sort_by_key(|n| n.to_lowercase());
    out.dedup();
    out
}

/// The font part of the settings: samples in their own face, then a list of
/// everything installed.
pub fn font_picker(current: &str, installed: &[String]) -> String {
    const SET: &str = "rabbithole://settings/set?key=ui_font";
    let sel = |on: bool| if on { " sel" } else { "" };
    let mut out = format!("<h3>Interface font</h3><div class=\"chips\"><a class=\"toggle{}\" style=\"font-family:'{UI_FAMILY}'\" href=\"{SET}&amp;value=\">Inter</a>", sel(current.is_empty()));
    for f in FONTS.iter().filter(|f| installed.iter().any(|i| i == *f)) {
        out.push_str(&format!("<a class=\"toggle{}\" style=\"font-family:'{f}'\" href=\"{SET}&amp;value={}\">{f}</a>", sel(*f == current), f.replace(' ', "%20")));
    }
    out.push_str("</div><form class=\"allfonts\" action=\"rabbithole://settings/set\" method=\"get\"><input type=\"hidden\" name=\"key\" value=\"ui_font\"><select name=\"value\" onchange=\"name='y'+Math.round(scrollY);this.form.submit()\"><option value=\"\">All installed fonts</option>");
    for f in installed {
        let f = super::pages::escape(f);
        out.push_str(&format!("<option value=\"{f}\"{}>{f}</option>", if f == current { " selected" } else { "" }));
    }
    out + "</select><noscript><input type=\"submit\" value=\"Save\"></noscript></form>"
}

fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b)
}

fn vars(p: &Palette) -> String {
    let tint = mix(p.panel_bg, p.accent, 0.28);
    format!(
        "--page:{};--surface:{};--soft:{};--fg:{};--muted:{};--line:{};--accent:{};--on-accent:{};--tint:{};--on-tint:{};--danger:{};--off:{}",
        hex(p.page_bg),
        hex(p.panel_bg),
        hex(p.row_alt),
        hex(p.text),
        hex(p.text_muted),
        hex(p.separator),
        hex(p.accent),
        hex(p.on_accent),
        hex(tint),
        hex(readable(p.accent, p.text, &[tint])),
        hex(p.insecure),
        hex(p.text_muted),
    )
}

/// The custom properties of the internal pages.
pub fn page_css() -> String {
    let l = look();
    let font = FONT.read().unwrap_or_else(|e| e.into_inner());
    let font = if font.is_empty() { String::new() } else { format!("'{font}',") };
    format!(":root{{color-scheme:{};--font:{font}'{UI_FAMILY}',sans-serif;{}}}", if l.dark { "dark" } else { "light" }, vars(l.palette))
}

/// A small still of a background for the theme cards.
fn still(backdrop: Backdrop, ink: Color) -> String {
    let c = hex(ink);
    let ring = |x: f32, y: f32, r: f32, o: f32| format!("<circle cx=\"{x}\" cy=\"{y}\" r=\"{r}\" fill=\"none\" stroke=\"{c}\" stroke-opacity=\"{o}\" stroke-width=\"1\"/>");
    let around = |n: usize, d: f32, r: f32, o: f32| (0..n).map(|i| (i as f32 * std::f32::consts::TAU / n as f32).sin_cos()).map(|(s, k)| ring(100.0 + d * k, 62.0 + d * s, r, o)).collect::<String>();
    let body = match backdrop {
        Backdrop::None => return String::new(),
        Backdrop::Orbit => around(12, 17.0, 17.0, 0.22) + &ring(100.0, 62.0, 42.0, 0.35) + &ring(100.0, 62.0, 47.0, 0.35),
        Backdrop::Flower => around(6, 15.0, 15.0, 0.35) + &around(6, 26.0, 15.0, 0.25) + &ring(100.0, 62.0, 15.0, 0.35) + &ring(100.0, 62.0, 43.0, 0.35),
        Backdrop::Dots => (0..60).map(|i| format!("<circle cx=\"{}\" cy=\"{}\" r=\"1\" fill=\"{c}\" fill-opacity=\"{}\"/>", 14 + i % 12 * 16, 36 + i / 12 * 16, if i % 7 == 3 { 0.9 } else { 0.35 })).collect(),
    };
    format!("<svg viewBox=\"0 0 200 112\">{body}</svg>")
}

/// The theme, accent and background pickers of the settings page.
pub fn picker(current: &str, accent: &str, backdrop: &str, os_dark: bool, fonts: &str) -> String {
    const SET: &str = "rabbithole://settings/set?key=";
    let sel = |on: bool| if on { " sel" } else { "" };
    let mut out = String::from("<div class=\"card pick\"><h3>Theme</h3><div class=\"themes\">");
    let plain = [("system", "Like the system", os_dark), ("light", "Light", false), ("dark", "Dark", true)];
    let all = THEMES.iter().map(|t| (t.id, t.name, Some(t), false)).chain(plain.iter().map(|(id, name, dark)| (*id, *name, None, *dark)));
    for (id, name, theme, dark) in all {
        // Previews show the accent and background that would really be used.
        let (p, _, back, _) = compose(theme, dark, accent, backdrop);
        out.push_str(&format!(
            "<a class=\"theme{}\" href=\"{SET}theme&amp;value={id}\"><span class=\"pv\" style=\"background-color:{}\">{}<i style=\"background:{}\"></i><s style=\"background:{}\"></s><b style=\"background:{};border-color:{}\"></b><u style=\"background:{}\"></u></span>{name}</a>",
            sel(id == current),
            hex(p.page_bg),
            still(back, p.accent),
            hex(p.chrome_bg),
            hex(p.tab_bg),
            hex(p.panel_bg),
            hex(p.separator),
            hex(p.accent),
        ));
    }
    out.push_str(&format!("</div><h3>Accent colour</h3><div class=\"chips\"><a class=\"toggle{}\" href=\"{SET}accent&amp;value=\">Theme's own</a>", sel(accent.is_empty())));
    for (id, name, c) in ACCENTS {
        out.push_str(&format!("<a class=\"dot{}\" title=\"{name}\" href=\"{SET}accent&amp;value={id}\"><i style=\"background:{}\"></i></a>", sel(*id == accent), hex(rgb(*c))));
    }
    out.push_str("</div>");
    if cfg!(windows) {
        out.push_str(&format!("<h3>Start page background</h3><div class=\"chips\"><a class=\"toggle{}\" href=\"{SET}pattern&amp;value=\">Theme's own</a>", sel(backdrop.is_empty())));
        for (id, name, _) in Backdrop::ALL {
            out.push_str(&format!("<a class=\"toggle{}\" href=\"{SET}pattern&amp;value={id}\">{name}</a>", sel(id == backdrop)));
        }
        out.push_str("</div><p class=\"help\">Drawn by the graphics card, only while the start page is in front.</p>");
    }
    out.push_str(fonts);
    out + "</div>"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_is_legible_with_every_accent() {
        let accents: Vec<&str> = std::iter::once("").chain(ACCENTS.iter().map(|a| a.0)).collect();
        for t in THEMES {
            for a in &accents {
                let (p, dark, ..) = compose(Some(t), false, a, "");
                assert_eq!(dark, !t.light);
                for (what, fg, bg) in [
                    ("text", p.text, p.chrome_bg),
                    ("active tab", p.text, p.tab_bg),
                    ("inactive tab", p.text_muted, p.tab_bar_bg),
                    ("menu", p.text, p.menu_bg),
                    ("address", p.text_muted, p.field_bg),
                    ("link", p.accent, p.page_bg),
                    ("link on a card", p.accent, p.panel_bg),
                    ("button", p.on_accent, p.accent),
                    ("toast", p.toast_fg, p.toast_bg),
                ] {
                    assert!(contrast(fg, bg) >= 4.4, "{} / {a}: {what} {:.2}", t.id, contrast(fg, bg));
                }
            }
        }
    }

    /// Menus, cards and bars over the start page must hide its background.
    #[cfg(windows)]
    #[test]
    fn surfaces_cover_the_moving_background() {
        let all = THEMES.iter().map(|t| (t.id, Some(t), false)).chain([("light", None, false), ("dark", None, true)]);
        for (id, theme, dark) in all {
            let p = compose(theme, dark, "", "").0;
            for c in [p.menu_bg, p.panel_bg, p.chrome_bg, p.toast_bg] {
                assert_eq!(super::super::layer::bareness(c.to_u32(), p.page_bg.to_u32()), 0, "{id} {c:?}");
            }
        }
    }

    #[test]
    fn ids_are_unique_and_unknown_ones_fall_back() {
        for (i, t) in THEMES.iter().enumerate() {
            assert!(find(t.id).is_some_and(|f| std::ptr::eq(f, t)), "{i}");
            assert!(!matches!(t.id, "system" | "light" | "dark"));
        }
        let (p, dark, backdrop, _) = compose(None, true, "nope", "nope");
        assert!(p == DARK && dark && backdrop == Backdrop::Orbit);
        assert_eq!(compose(find("temple"), true, "", "none").2, Backdrop::None);
    }
}
