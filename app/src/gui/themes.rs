//! Colour themes of the interface: a few seed colours each, from which the
//! whole palette follows, plus an optional accent and background pattern.

use std::sync::RwLock;

use rabbithole_engine::gfx::{Canvas, Color, Family, FontContext, FontId, Rect};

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
    /// Second colour of the pattern.
    accent2: u32,
    pattern: Pattern,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pattern {
    None,
    Dots,
    Grid,
    Waves,
    Stars,
    Hex,
    Paws,
    Hearts,
    Sakura,
    Circuit,
}

impl Pattern {
    pub const ALL: [(&'static str, &'static str, Pattern); 10] = [
        ("none", "Plain", Pattern::None),
        ("dots", "Dots", Pattern::Dots),
        ("grid", "Grid", Pattern::Grid),
        ("waves", "Waves", Pattern::Waves),
        ("stars", "Stars", Pattern::Stars),
        ("hex", "Honeycomb", Pattern::Hex),
        ("paws", "Paws", Pattern::Paws),
        ("hearts", "Hearts", Pattern::Hearts),
        ("sakura", "Petals", Pattern::Sakura),
        ("circuit", "Circuit", Pattern::Circuit),
    ];

    /// The seamless tile as SVG: its size and body, drawn in `a` and `b`.
    fn tile(self, a: &str, b: &str) -> Option<(f32, f32, String)> {
        let line = |c: &str, w: f32, d: &str| format!("<path d='{d}' fill='none' stroke='{c}' stroke-width='{w}' stroke-linecap='round' stroke-linejoin='round'/>");
        let fill = |c: &str, d: &str| format!("<path d='{d}' fill='{c}'/>");
        let dot = |c: &str, x: f32, y: f32, r: f32| format!("<circle cx='{x}' cy='{y}' r='{r}' fill='{c}'/>");
        Some(match self {
            Pattern::None => return None,
            Pattern::Dots => (DOT_STEP, DOT_STEP, dot(a, DOT_STEP / 2.0, DOT_STEP / 2.0, 1.1)),
            Pattern::Grid => (48.0, 48.0, line(a, 1.0, "M0 24.5H48M24.5 0V48") + &line(b, 1.4, "M20.5 24.5H28.5M24.5 20.5V28.5")),
            Pattern::Waves => (
                120.0,
                48.0,
                line(a, 1.2, "M0 12C20 2 40 2 60 12C80 22 100 22 120 12") + &line(b, 1.0, "M0 36C20 46 40 46 60 36C80 26 100 26 120 36"),
            ),
            Pattern::Stars => (
                160.0,
                160.0,
                fill(b, "M40 28C41 36 44 39 52 40C44 41 41 44 40 52C39 44 36 41 28 40C36 39 39 36 40 28z")
                    + &fill(a, "M118 104C118.7 109 121 111.300 126 112C121 112.700 118.700 115 118 120C117.300 115 115 112.700 110 112C115 111.300 117.300 109 118 104z")
                    + &[(98.0, 22.0, 1.2), (140.0, 58.0, 0.9), (14.0, 90.0, 1.1), (74.0, 78.0, 0.8), (62.0, 136.0, 1.3), (22.0, 146.0, 0.8), (150.0, 144.0, 1.0)].map(|(x, y, r)| dot(a, x, y, r)).concat(),
            ),
            Pattern::Hex => (
                90.0,
                52.0,
                line(a, 1.1, "M15 0L30 26L15 52M75 0L60 26L75 52M30 26H60M0 0H15M75 0H90M0 52H15M75 52H90") + &dot(b, 30.0, 26.0, 1.6) + &dot(b, 60.0, 26.0, 1.6),
            ),
            Pattern::Paws => {
                let paw = |c: &str, x: f32, y: f32, k: f32| {
                    let e = |dx: f32, dy: f32, rx: f32, ry: f32| format!("<ellipse cx='{}' cy='{}' rx='{}' ry='{}' fill='{c}'/>", x + dx * k, y + dy * k, rx * k, ry * k);
                    e(0.0, 5.0, 7.0, 5.6) + &e(-9.0, -2.0, 2.6, 3.6) + &e(-3.4, -7.0, 2.7, 3.8) + &e(3.4, -7.0, 2.7, 3.8) + &e(9.0, -2.0, 2.6, 3.6)
                };
                (120.0, 120.0, paw(a, 32.0, 34.0, 1.0) + &paw(b, 92.0, 92.0, 0.8) + &dot(a, 88.0, 30.0, 1.4) + &dot(b, 30.0, 92.0, 1.4))
            }
            Pattern::Hearts => {
                let heart = |x: f32, y: f32, k: f32| {
                    let p = |dx: f32, dy: f32| format!("{} {}", x + dx * k, y + dy * k);
                    format!("M{}C{} {} {}C{} {} {}z", p(0.0, 8.0), p(-14.0, -1.0), p(-7.0, -11.0), p(0.0, -4.0), p(7.0, -11.0), p(14.0, -1.0), p(0.0, 8.0))
                };
                (110.0, 110.0, fill(a, &heart(28.0, 30.0, 1.0)) + &line(b, 1.3, &heart(82.0, 84.0, 1.2)) + &dot(b, 82.0, 26.0, 1.3) + &dot(a, 26.0, 86.0, 1.3))
            }
            Pattern::Sakura => (
                140.0,
                140.0,
                fill(a, "M30 20C42 22 46 34 38 46L34 42L32 48C22 42 20 28 30 20z")
                    + &fill(b, "M104 84C108 94 102 104 90 106L91 101L86 101C86 90 94 84 104 84z")
                    + &fill(a, "M96 26C102 24 108 28 109 35L106 34L105 37C99 37 95 32 96 26z")
                    + &fill(b, "M36 104C40 108 40 114 35 118L34 115L31 116C29 110 31 105 36 104z"),
            ),
            Pattern::Circuit => (
                140.0,
                140.0,
                line(a, 1.2, "M0 40H36L52 56H92L108 40H140M70 140V108L86 92H112M20 140V96L34 82")
                    + &line(b, 1.2, "M70 0V22L58 34")
                    + &dot(b, 58.0, 34.0, 2.6)
                    + &dot(b, 112.0, 92.0, 2.6)
                    + &dot(a, 34.0, 82.0, 2.6),
            ),
        })
    }
}

/// Distance between the dots, CSS px.
pub const DOT_STEP: f32 = 22.0;

const fn t(id: &'static str, name: &'static str, light: bool, c: [u32; 7], pattern: Pattern) -> Theme {
    Theme { id, name, light, bg: c[0], panel: c[1], card: c[2], text: c[3], muted: c[4], accent: c[5], accent2: c[6], pattern }
}

/// The themes besides the plain light and dark ones.
pub const THEMES: &[Theme] = &[
    // Black workshops with a dotted canvas.
    t("ink", "Ink", false, [0x0c0c0e, 0x161618, 0x212124, 0xececef, 0xa3a3ab, 0x8b7cf6, 0x5fd0ff], Pattern::Dots),
    t("ember", "Ember", false, [0x0b0a09, 0x161412, 0x23201c, 0xf4efe9, 0xada49a, 0xff8a1f, 0xff4d2e], Pattern::Dots),
    t("mint", "Mint", false, [0x090c0b, 0x121716, 0x1c2321, 0xe9f3ef, 0x99aaa3, 0x35d6a0, 0x4cc3ff], Pattern::Dots),
    t("ocean", "Ocean", false, [0x080b11, 0x10151e, 0x1a212d, 0xe9eff8, 0x98a5b8, 0x3ea6ff, 0x4fe3d0], Pattern::Dots),
    t("crimson", "Crimson", false, [0x0d090a, 0x181213, 0x241b1d, 0xf6ecee, 0xb09ea1, 0xff3355, 0xff8a5c], Pattern::Dots),
    t("acid", "Acid", false, [0x0a0b08, 0x141610, 0x1f2219, 0xf1f4e8, 0xa5aa97, 0xc6f135, 0x35d6a0], Pattern::Dots),
    t("mono", "Mono", false, [0x000000, 0x0e0e0e, 0x1a1a1a, 0xf2f2f2, 0x9c9c9c, 0xf2f2f2, 0x8a8a8a], Pattern::Dots),
    // Moods.
    t("aurora", "Aurora", false, [0x07101c, 0x0d1a2b, 0x14253b, 0xecf6ff, 0x96b5d4, 0x38bdf8, 0xc084fc], Pattern::Waves),
    t("neon", "Neon", false, [0x05040c, 0x0d0b1d, 0x171331, 0xf4f6ff, 0xa6a9d6, 0xff3cc8, 0x00f5ff], Pattern::Circuit),
    t("cyberpunk", "Cyberpunk", false, [0x08090f, 0x10121e, 0x1b1f32, 0xf4f5fa, 0xa1a6c2, 0xfcee0a, 0x00f0ff], Pattern::Grid),
    t("synthwave", "Synthwave", false, [0x120924, 0x1b1036, 0x281a4d, 0xfaf0ff, 0xc4a5e0, 0xff5a9f, 0x36f9f6], Pattern::Grid),
    t("matrix", "Matrix", false, [0x020804, 0x07140b, 0x0d2114, 0xdcffe6, 0x7cc995, 0x00ff66, 0x00e5b0], Pattern::Circuit),
    t("deep-space", "Deep space", false, [0x04060a, 0x0b0e15, 0x141924, 0xf2f4f8, 0x98a0ad, 0xe08743, 0xc8d6e8], Pattern::Stars),
    t("hive", "Hive", false, [0x0e0b05, 0x1a150b, 0x272013, 0xfbf3e0, 0xb8a98a, 0xffc400, 0xff9000], Pattern::Hex),
    t("night-cat", "Night cat", false, [0x140c1b, 0x1f132b, 0x2c1c3e, 0xfff0fa, 0xcfa7c7, 0xff6ec7, 0x7de2fc], Pattern::Paws),
    // Known from code editors.
    t("one-dark", "One Dark", false, [0x21252b, 0x2b3038, 0x373d48, 0xdce0e5, 0xa9afbc, 0x74ade8, 0xc678dd], Pattern::None),
    t("tokyo-night", "Tokyo Night", false, [0x16161e, 0x1f2030, 0x2a2d42, 0xc8d1f7, 0xa0a8cc, 0x7aa2f7, 0xbb9af7], Pattern::Dots),
    t("catppuccin", "Catppuccin", false, [0x181825, 0x24243a, 0x313244, 0xcdd6f4, 0xa6adc8, 0xcba6f7, 0xf5c2e7], Pattern::Dots),
    t("gruvbox", "Gruvbox", false, [0x1d2021, 0x2a2827, 0x3c3836, 0xebdbb2, 0xbdae93, 0xfe8019, 0xb8bb26], Pattern::None),
    t("nord", "Nord", false, [0x2a303b, 0x353c4a, 0x434c5e, 0xeceff4, 0xaeb7c6, 0x88c0d0, 0xa3be8c], Pattern::None),
    // Light.
    t("paper", "Paper", true, [0xfbfaf6, 0xeae7de, 0xffffff, 0x23211c, 0x625d52, 0x9a5b1e, 0x3c7a6b], Pattern::Dots),
    t("sky", "Sky", true, [0xf6faff, 0xdbe8f8, 0xffffff, 0x14202e, 0x4e5f73, 0x0b63ce, 0x0b8a8a], Pattern::Dots),
    t("sakura", "Sakura", true, [0xfdf5f7, 0xf6dce5, 0xffffff, 0x3e212c, 0x7c5060, 0xc23467, 0xd9785a], Pattern::Sakura),
    t("candy", "Candy", true, [0xfff6fa, 0xffd8ea, 0xffffff, 0x47203f, 0x7f4c74, 0xc92a78, 0x8a63e8], Pattern::Hearts),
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
    let a = readable(rgb(accent), p.text, &[p.chrome_bg, p.menu_bg, p.page_bg, p.panel_bg, p.field_bg]);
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
        // The toolbar and the active tab are one surface above the tab strip.
        let (strip, bar) = if self.light { (panel, card) } else { (bg, panel) };
        let field = if self.light { mix(panel, card, 0.45) } else { mix(panel, bg, 0.55) };
        let menu = if self.light { card } else { mix(panel, card, 0.6) };
        let surfaces = [bg, strip, bar, field, menu];
        let p = Palette {
            chrome_bg: bar,
            tab_bar_bg: strip,
            tab_hover_bg: if self.light { mix(panel, text, 0.08) } else { card },
            separator: mix(bar, text, 0.12),
            text,
            text_muted: readable(rgb(self.muted), text, &surfaces),
            text_disabled: mix(bar, text, 0.38),
            hover_bg: text.with_alpha(24),
            field_bg: field,
            field_border: mix(card, text, 0.2),
            scroll_thumb: text.with_alpha(100),
            menu_bg: menu,
            page_bg: bg,
            panel_bg: if self.light { mix(bg, card, 0.6) } else { mix(bg, panel, 0.8) },
            row_alt: mix(bg, panel, if self.light { 0.4 } else { 1.0 }),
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
    pub pattern: Pattern,
    accent2: Color,
}

static LOOK: RwLock<Look> = RwLock::new(Look { palette: &LIGHT, dark: false, pattern: Pattern::None, accent2: LIGHT.accent });

pub fn look() -> Look {
    *LOOK.read().unwrap_or_else(|e| e.into_inner())
}

/// The palette and pattern of a theme (`None`: plain light or dark) with
/// the accent and pattern chosen by id ("" leaves the theme's own).
fn compose(theme: Option<&Theme>, dark: bool, accent: &str, pattern: &str) -> (Palette, bool, Pattern, Color) {
    let accent = ACCENTS.iter().find(|a| a.0 == accent).map(|a| a.2);
    let mut p = theme.map(Theme::palette).unwrap_or(if dark { DARK } else { LIGHT });
    if let Some(a) = accent {
        p = with_accent(p, a);
    }
    let own = theme.map(|t| t.pattern).unwrap_or(Pattern::None);
    let pattern = Pattern::ALL.iter().find(|x| x.0 == pattern).map(|x| x.2).unwrap_or(own);
    let second = theme.filter(|_| accent.is_none()).map(|t| rgb(t.accent2)).unwrap_or(p.accent);
    (p, theme.map(|t| !t.light).unwrap_or(dark), pattern, second)
}

/// Paint the interface with these from now on.
pub fn apply(theme: Option<&Theme>, dark: bool, accent: &str, pattern: &str) {
    let (palette, dark, pattern, accent2) = compose(theme, dark, accent, pattern);
    let mut look = LOOK.write().unwrap_or_else(|e| e.into_inner());
    // A palette lives on after the change: painting code holds references.
    // It is small and only made when the user picks another one.
    let palette = if *look.palette == palette { look.palette } else { Box::leak(Box::new(palette)) };
    *look = Look { palette, dark, pattern, accent2 };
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

/// The pattern as a CSS `background-image` value.
fn css_pattern(p: &Palette, pattern: Pattern, second: Color) -> Option<String> {
    // Faint: the pattern must never compete with text.
    let k = match (pattern, luminance(p.page_bg) > 0.4) {
        (Pattern::Dots, _) => 0.2,
        (Pattern::Grid, _) => 0.1,
        (_, true) => 0.13,
        (_, false) => 0.12,
    };
    // Dots stay neutral, everything else takes the theme's colours.
    let a = mix(p.page_bg, if pattern == Pattern::Dots { p.text } else { p.accent }, k);
    let b = mix(p.page_bg, second, k * 1.6);
    let (w, h, body) = pattern.tile(&hex(a), &hex(b))?;
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}' viewBox='0 0 {w} {h}'>{body}</svg>");
    Some(format!("url(\"data:image/svg+xml,{}\")", svg.replace('%', "%25").replace('#', "%23").replace('<', "%3C").replace('>', "%3E")))
}

/// The custom properties and page background of the internal pages.
pub fn page_css() -> String {
    let l = look();
    let bg = css_pattern(l.palette, l.pattern, l.accent2).map(|i| format!("body{{background-image:{i}}}")).unwrap_or_default();
    let font = FONT.read().unwrap_or_else(|e| e.into_inner());
    let font = if font.is_empty() { String::new() } else { format!("'{font}',") };
    format!(":root{{color-scheme:{};--font:{font}'{UI_FAMILY}',sans-serif;{}}}{bg}", if l.dark { "dark" } else { "light" }, vars(l.palette))
}

/// On the start page the dots light up around the pointer. Work happens
/// only while the pointer moves, on a small canvas.
pub fn glow() -> String {
    let l = look();
    if l.pattern != Pattern::Dots {
        return String::new();
    }
    format!(
        "<canvas id=\"glow\" width=\"330\" height=\"330\"></canvas><script>(()=>{{const S={DOT_STEP},N=15,c=document.getElementById('glow'),g=c.getContext('2d');document.body.prepend(c);let x=0,y=0,w=0;const d=()=>{{w=0;const X=Math.floor(x/S)-7,Y=Math.floor(y/S)-7;c.style.transform='translate('+X*S+'px,'+Y*S+'px)';g.clearRect(0,0,330,330);for(let i=0;i<N;i++)for(let j=0;j<N;j++){{const a=(i+.5)*S,b=(j+.5)*S,k=1-Math.hypot(X*S+a-x,Y*S+b-y)/160;if(k<=0)continue;g.globalAlpha=Math.min(1,k*1.5);g.fillStyle=(i+X+j+Y)%5?'{}':'{}';g.beginPath();g.arc(a,b,1.1+2*k,0,7);g.fill()}}}};addEventListener('mousemove',e=>{{x=e.pageX;y=e.pageY;w||(w=requestAnimationFrame(d))}});document.documentElement.addEventListener('mouseleave',()=>g.clearRect(0,0,330,330))}})()</script>",
        hex(l.palette.accent),
        hex(l.accent2)
    )
}

/// Dots over the empty part of the tab strip.
pub fn draw_strip_pattern(canvas: &mut Canvas, r: Rect, s: f32) {
    let l = look();
    if l.pattern != Pattern::Dots {
        return;
    }
    let step = 11.0 * s;
    let d = s.round().max(1.0);
    let c = l.palette.text.with_alpha(26);
    let mut y = r.y + step / 2.0;
    while y < r.bottom() {
        let mut x = r.x + step / 2.0;
        while x < r.right() {
            canvas.fill_rect(Rect::new(x.round(), y.round(), d, d), c);
            x += step;
        }
        y += step;
    }
}

/// The theme, accent and background pickers of the settings page.
pub fn picker(current: &str, accent: &str, pattern: &str, os_dark: bool, fonts: &str) -> String {
    const SET: &str = "rabbithole://settings/set?key=";
    let sel = |on: bool| if on { " sel" } else { "" };
    let mut out = String::from("<div class=\"card pick\"><h3>Theme</h3><div class=\"themes\">");
    let plain = [("system", "Like the system", os_dark), ("light", "Light", false), ("dark", "Dark", true)];
    let all = plain.iter().map(|(id, name, dark)| (*id, *name, None, *dark)).chain(THEMES.iter().map(|t| (t.id, t.name, Some(t), false)));
    for (id, name, theme, dark) in all {
        // Previews show the accent and pattern that would really be used.
        let (p, _, pat, second) = compose(theme, dark, accent, pattern);
        let bg = css_pattern(&p, pat, second).map(|i| format!(";background-image:{}", i.replace('"', "&quot;"))).unwrap_or_default();
        out.push_str(&format!(
            "<a class=\"theme{}\" href=\"{SET}theme&amp;value={id}\"><span class=\"pv\" style=\"background-color:{}{bg}\"><i style=\"background:{}\"></i><b style=\"background:{}\"></b><u style=\"background:{}\"></u></span>{name}</a>",
            sel(id == current),
            hex(p.page_bg),
            hex(p.chrome_bg),
            hex(p.accent),
            hex(p.text_muted),
        ));
    }
    out.push_str(&format!("</div><h3>Accent colour</h3><div class=\"chips\"><a class=\"toggle{}\" href=\"{SET}accent&amp;value=\">Theme's own</a>", sel(accent.is_empty())));
    for (id, name, c) in ACCENTS {
        out.push_str(&format!("<a class=\"dot{}\" title=\"{name}\" href=\"{SET}accent&amp;value={id}\"><i style=\"background:{}\"></i></a>", sel(*id == accent), hex(rgb(*c))));
    }
    out.push_str(&format!("</div><h3>Background</h3><div class=\"chips\"><a class=\"toggle{}\" href=\"{SET}pattern&amp;value=\">Theme's own</a>", sel(pattern.is_empty())));
    for (id, name, _) in Pattern::ALL {
        out.push_str(&format!("<a class=\"toggle{}\" href=\"{SET}pattern&amp;value={id}\">{name}</a>", sel(id == pattern)));
    }
    out.push_str("</div>");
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

    #[test]
    fn ids_are_unique_and_unknown_ones_fall_back() {
        for (i, t) in THEMES.iter().enumerate() {
            assert!(find(t.id).is_some_and(|f| std::ptr::eq(f, t)), "{i}");
            assert!(!matches!(t.id, "system" | "light" | "dark"));
        }
        let (p, dark, pattern, _) = compose(None, true, "nope", "nope");
        assert!(p == DARK && dark && pattern == Pattern::None);
        assert!(css_pattern(&p, Pattern::None, p.accent).is_none());
        let css = css_pattern(&p, Pattern::Hearts, p.accent).unwrap();
        assert!(!css.contains('#') && !css.contains('<') && css.matches('"').count() == 2);
    }
}
