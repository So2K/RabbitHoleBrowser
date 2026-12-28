//! Browser chrome geometry, colours and widgets: tab bar, toolbar,
//! bookmarks bar, find bar, status bar, devtools pane, menus and
//! dropdowns. Everything is drawn on the sheet with the engine's own
//! rasterizer.


use rabbithole_engine::dom::NodeId;
use rabbithole_engine::gfx::{Color, FontContext, FontId, Rect};
use rabbithole_engine::net::Url;

use super::icons::{draw_icon, Icon};
use super::sheet::Sheet;
use super::tabstrip;

pub const TAB_H: f32 = 41.0;
pub const TOOLBAR_H: f32 = 48.0;
pub const BOOKMARKS_H: f32 = 34.0;
pub const FIND_H: f32 = 44.0;
pub const PROMPT_H: f32 = 46.0;
/// Height of the link and message bubble over the bottom of the page.
pub const STATUS_H: f32 = 24.0;
/// Width of each of the three window buttons in the tab strip.
pub const CAPTION_W: f32 = 46.0;
pub const POPUP_RADIUS: f32 = 12.0;
pub const DEVTOOLS_H: f32 = 260.0;
pub const TOAST_H: f32 = 30.0;
pub const PROGRESS_H: f32 = 2.0;
pub const BUTTON: f32 = 34.0;
pub const GAP: f32 = 2.0;
pub const RADIUS: f32 = 10.0;
pub const SCROLLBAR_W: f32 = 8.0;
pub const UI_FONT: f32 = 13.0;

// Colours used on page overlays (painted by the content threads).
pub const TEXT: Color = Color::rgb(0x20, 0x21, 0x24);
pub const ACCENT: Color = Color::rgb(0x1a, 0x73, 0xe8);
pub const SELECTION: Color = Color::rgba(0x1a, 0x73, 0xe8, 70);
pub const FIND_MATCH: Color = Color::rgba(0xff, 0xeb, 0x3b, 150);
pub const FIND_CURRENT: Color = Color::rgba(0xff, 0x98, 0x00, 190);
pub const STAR: Color = Color::rgb(0xf9, 0xab, 0x00);

/// Chrome colours of a theme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Palette {
    pub chrome_bg: Color,
    pub tab_bar_bg: Color,
    /// The active tab.
    pub tab_bg: Color,
    pub tab_hover_bg: Color,
    pub separator: Color,
    pub text: Color,
    pub text_muted: Color,
    pub text_disabled: Color,
    pub hover_bg: Color,
    pub accent: Color,
    /// Text and glyphs drawn on an `accent` fill.
    pub on_accent: Color,
    pub field_bg: Color,
    pub field_border: Color,
    pub selection: Color,
    pub scroll_thumb: Color,
    pub menu_bg: Color,
    pub shadow: Color,
    pub page_bg: Color,
    pub secure: Color,
    pub insecure: Color,
    pub private_bg: Color,
    /// Labels on the private-mode tab bar.
    pub private_fg: Color,
    pub panel_bg: Color,
    pub row_alt: Color,
    pub error_bg: Color,
    pub error_fg: Color,
    pub warn_bg: Color,
    pub warn_fg: Color,
    pub input_fg: Color,
    pub result_fg: Color,
    pub notice_bg: Color,
    pub toast_bg: Color,
    pub toast_fg: Color,
}

/// Neutral greys with one blue accent, so that the interface stays out of
/// the way of the page. Text and strokes in the accent are legible on every
/// surface of their theme (WCAG AA).
pub const LIGHT: Palette = Palette {
    chrome_bg: Color::rgb(0xef, 0xf0, 0xf3),
    tab_bar_bg: Color::rgb(0xef, 0xf0, 0xf3),
    tab_bg: Color::WHITE,
    tab_hover_bg: Color::rgb(0xe5, 0xe7, 0xea),
    separator: Color::rgb(0xe1, 0xe3, 0xe6),
    text: Color::rgb(0x1f, 0x1f, 0x1f),
    text_muted: Color::rgb(0x5a, 0x5e, 0x63),
    text_disabled: Color::rgb(0xa9, 0xad, 0xb2),
    hover_bg: Color::rgba(0x1f, 0x1f, 0x1f, 20),
    accent: Color::rgb(0x0b, 0x57, 0xd0),
    on_accent: Color::WHITE,
    field_bg: Color::WHITE,
    field_border: Color::rgb(0xc4, 0xc7, 0xcc),
    selection: Color::rgba(0x0b, 0x57, 0xd0, 70),
    scroll_thumb: Color::rgba(0x1f, 0x1f, 0x1f, 90),
    menu_bg: Color::WHITE,
    shadow: Color::rgba(0, 0, 0, 70),
    page_bg: Color::rgb(0xf6, 0xf7, 0xf9),
    secure: Color::rgb(0x14, 0x6c, 0x2e),
    insecure: Color::rgb(0xb3, 0x26, 0x1e),
    private_bg: Color::rgb(0x28, 0x29, 0x2c),
    private_fg: Color::rgb(0xe8, 0xea, 0xed),
    panel_bg: Color::WHITE,
    row_alt: Color::rgb(0xf1, 0xf3, 0xf4),
    error_bg: Color::rgb(0xfd, 0xec, 0xec),
    error_fg: Color::rgb(0xa4, 0x16, 0x1a),
    warn_bg: Color::rgb(0xff, 0xf4, 0xd6),
    warn_fg: Color::rgb(0x6b, 0x45, 0x00),
    input_fg: Color::rgb(0x0b, 0x57, 0xd0),
    result_fg: Color::rgb(0x0b, 0x57, 0xd0),
    notice_bg: Color::rgb(0xe8, 0xf0, 0xfe),
    toast_bg: Color::rgb(0x30, 0x30, 0x30),
    toast_fg: Color::rgb(0xf2, 0xf2, 0xf2),
};

pub const DARK: Palette = Palette {
    chrome_bg: Color::rgb(0x20, 0x21, 0x24),
    tab_bar_bg: Color::rgb(0x20, 0x21, 0x24),
    tab_bg: Color::rgb(0x36, 0x37, 0x3b),
    tab_hover_bg: Color::rgb(0x2b, 0x2c, 0x30),
    separator: Color::rgb(0x36, 0x38, 0x3c),
    text: Color::rgb(0xe3, 0xe3, 0xe3),
    text_muted: Color::rgb(0xb4, 0xb7, 0xba),
    text_disabled: Color::rgb(0x75, 0x78, 0x7b),
    hover_bg: Color::rgba(0xff, 0xff, 0xff, 26),
    accent: Color::rgb(0xa8, 0xc7, 0xfa),
    on_accent: Color::rgb(0x06, 0x2e, 0x6f),
    field_bg: Color::rgb(0x18, 0x19, 0x1b),
    field_border: Color::rgb(0x5f, 0x63, 0x68),
    selection: Color::rgba(0xa8, 0xc7, 0xfa, 90),
    scroll_thumb: Color::rgba(0xe3, 0xe3, 0xe3, 110),
    menu_bg: Color::rgb(0x2b, 0x2b, 0x2b),
    shadow: Color::rgba(0, 0, 0, 150),
    page_bg: Color::rgb(0x18, 0x19, 0x1b),
    secure: Color::rgb(0x6d, 0xd5, 0x8c),
    insecure: Color::rgb(0xf2, 0xb8, 0xb5),
    private_bg: Color::rgb(0x17, 0x18, 0x1a),
    private_fg: Color::rgb(0xe8, 0xea, 0xed),
    panel_bg: Color::rgb(0x23, 0x24, 0x27),
    row_alt: Color::rgb(0x2e, 0x2e, 0x2e),
    error_bg: Color::rgb(0x3b, 0x20, 0x20),
    error_fg: Color::rgb(0xff, 0xb4, 0xab),
    warn_bg: Color::rgb(0x33, 0x2b, 0x14),
    warn_fg: Color::rgb(0xf5, 0xd2, 0x6b),
    input_fg: Color::rgb(0xa8, 0xc7, 0xfa),
    result_fg: Color::rgb(0xa8, 0xc7, 0xfa),
    notice_bg: Color::rgb(0x2f, 0x35, 0x40),
    toast_bg: Color::rgb(0xe3, 0xe3, 0xe3),
    toast_fg: Color::rgb(0x1f, 0x1f, 0x1f),
};

/// The brand Void colour (`rh_void` in the Android resources): the launch
/// screen's background.
pub const VOID: Color = Color::rgb(0x09, 0x0f, 0x19);

/// What the page area shows before a tab has any frame. On Android that is
/// the launch screen's Void in both chrome themes, so the first presented
/// frames continue the splash instead of flashing white (light theme).
pub fn unpainted_page_bg(p: &Palette, android: bool) -> Color {
    if android {
        VOID
    } else {
        p.page_bg
    }
}

/// The palette of the current theme.
pub fn pal() -> &'static Palette {
    super::themes::look().palette
}

/// Toolbar buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolButton {
    Back,
    Forward,
    Reload,
    Home,
    Star,
    Downloads,
    Menu,
    /// Tab switcher (mobile bottom bar only).
    Tabs,
}

impl ToolButton {
    pub const LEFT: [ToolButton; 4] = [ToolButton::Back, ToolButton::Forward, ToolButton::Reload, ToolButton::Home];
    pub const ALL: [ToolButton; 8] = [ToolButton::Back, ToolButton::Forward, ToolButton::Reload, ToolButton::Home, ToolButton::Star, ToolButton::Downloads, ToolButton::Menu, ToolButton::Tabs];
    /// Bottom bar order on mobile.
    pub const BOTTOM: [ToolButton; 6] = [ToolButton::Back, ToolButton::Forward, ToolButton::Home, ToolButton::Reload, ToolButton::Tabs, ToolButton::Menu];

    pub fn icon(self, loading: bool, bookmarked: bool) -> Icon {
        match self {
            ToolButton::Back => Icon::Back,
            ToolButton::Forward => Icon::Forward,
            ToolButton::Reload if loading => Icon::Close,
            ToolButton::Reload => Icon::Reload,
            ToolButton::Home => Icon::Home,
            ToolButton::Star if bookmarked => Icon::StarFilled,
            ToolButton::Star => Icon::Star,
            ToolButton::Downloads => Icon::Download,
            // The tab count is drawn in its place on phones.
            ToolButton::Menu | ToolButton::Tabs => Icon::Menu,
        }
    }

    pub fn tooltip(self) -> &'static str {
        match self {
            ToolButton::Back => "Back (Alt+Left)",
            ToolButton::Forward => "Forward (Alt+Right)",
            ToolButton::Reload => "Reload (F5) — Shift: bypass cache",
            ToolButton::Home => "Home page",
            ToolButton::Star => "Bookmark this page (Ctrl+D)",
            ToolButton::Downloads => "Downloads (Ctrl+J)",
            ToolButton::Menu => "Menu",
            ToolButton::Tabs => "Tabs",
        }
    }
}

/// Actions triggered from menus.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    NewTab,
    NewWindow,
    NewPrivateWindow,
    ReopenClosedTab,
    DuplicateTab,
    PinTab(usize),
    CloseOtherTabs(usize),
    CloseTabsToRight(usize),
    ReloadTab(usize),
    CloseTabAt(usize),
    SelectTab(usize),
    Back,
    Forward,
    Reload,
    Bookmarks,
    History,
    Downloads,
    Settings,
    ZoomIn,
    ZoomOut,
    ZoomReset,
    Find,
    PrintPdf,
    Quit,
    OpenInNewTab(Url),
    OpenInNewWindow(Url),
    /// A link of the page in a new window; `true`: a private one.
    OpenLinkInWindow(Url, bool),
    CopyLink(Url),
    SaveUrl(Url),
    CopySelection,
    SearchSelection,
    /// Open the current page in Google Translate.
    TranslatePage,
    /// Open ChatGPT with the selection (true) or the page address filled in.
    AskChatGpt(bool),
    /// Replace the page context menu with the less used page commands.
    MorePageCommands(f32, f32),
    ViewText,
    /// Open the page's reader view (about:reader).
    ReaderView,
    CopyPageUrl,
    /// Android: the system share sheet for the current page.
    SharePage,
    /// Android: share a link from the context menu.
    ShareLink(Url),
    /// Android: open the current page in another browser or app.
    OpenWith,
    /// Open the current page in the system's default browser (http/https only).
    OpenInDefaultBrowser,
    /// Open a link in the system's default browser (http/https only).
    OpenLinkInDefaultBrowser(Url),
    SelectOption(NodeId, usize),
    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "android", windows))]
    EmbeddedOption(super::embedded::Select, usize),
    ToggleBookmark,
    ToggleBookmarksBar,
    About,
    ToggleJavaScript,
    ToggleTrackerBlocking,
    /// Ads and trackers on or off for the current site (reloads the tab).
    ToggleSiteAds,
    /// Video autoplay allowed or blocked for the current site (reloads the tab).
    ToggleSiteAutoplay,
    /// Android: pin the page to the home screen.
    AddToHomeScreen,
    /// Cycle the cookie-dialog mode (off → reject → accept).
    CycleCookieConsent,
    AutoCookies,
    ToggleDevtools,
    /// A button of the downloads panel, for one download or for all.
    Download(super::downloads_panel::Verb, Option<u64>),
    /// The less used part of the main menu.
    MoreTools,
    Inspect(f32, f32),
    // Address bar menu.
    UrlCut,
    UrlCopy,
    UrlPaste,
    UrlPasteAndGo,
    UrlSelectAll,
    // Bookmarks bar.
    OpenBookmark(String, bool),
    RemoveBookmark(String),
}

#[derive(Debug, Clone)]
pub struct MenuItem {
    pub label: String,
    /// Keyboard shortcut shown right-aligned.
    pub shortcut: String,
    pub action: Action,
    pub enabled: bool,
    pub separator_before: bool,
    /// Drawn in the accent colour and bold (the entry to reach for first).
    pub prominent: bool,
}

impl MenuItem {
    pub fn new(label: &str, action: Action) -> MenuItem {
        MenuItem { label: label.into(), shortcut: String::new(), action, enabled: true, separator_before: false, prominent: false }
    }
    pub fn key(mut self, shortcut: &str) -> MenuItem {
        self.shortcut = shortcut.into();
        self
    }
    pub fn disabled(mut self, disabled: bool) -> MenuItem {
        self.enabled = !disabled;
        self
    }
    pub fn prominent(mut self) -> MenuItem {
        self.prominent = true;
        self
    }
    pub fn sep(mut self) -> MenuItem {
        self.separator_before = true;
        self
    }
}

/// Physical row positions, including separator gaps. A long select list
/// only needs to be laid out once, even during a long drag.
#[derive(Debug, Clone)]
struct MobileRows {
    tops: Vec<f32>,
    height: f32,
    offset: f32,
}

/// A popup menu (also used for `<select>` dropdowns and the context menu).
#[derive(Debug, Clone)]
pub struct Menu {
    pub rect: Rect,
    pub items: Vec<MenuItem>,
    pub hover: Option<usize>,
    pub item_h: f32,
    pub sep_h: f32,
    /// Space above the first row.
    pad_top: f32,
    /// First row, possibly partially visible on mobile.
    pub first_visible: usize,
    /// Desktop page size, or the initial number of whole rows on mobile.
    pub max_visible: usize,
    mobile: Option<MobileRows>,
    /// The downloads panel: the items are its clickable parts.
    panel: Option<super::downloads_panel::Panel>,
}

impl Menu {
    /// A panel in the menu's place, already laid out.
    pub fn panel(rect: Rect, items: Vec<MenuItem>, panel: super::downloads_panel::Panel, s: f32) -> Menu {
        let max_visible = items.len();
        Menu { rect, items, hover: None, item_h: 32.0 * s, sep_h: 9.0 * s, pad_top: 0.0, first_visible: 0, max_visible, mobile: None, panel: Some(panel) }
    }

    pub fn is_panel(&self) -> bool {
        self.panel.is_some()
    }

    /// Lay out a menu anchored at (x, y) in physical px, kept inside the window.
    #[allow(clippy::too_many_arguments)]
    pub fn new(x: f32, y: f32, items: Vec<MenuItem>, s: f32, fonts: &FontContext, font: FontId, win_w: f32, win_h: f32, mobile: bool) -> Menu {
        // Touch targets on phones: 48 dp rows, and no keyboard shortcuts.
        let item_h = if mobile { 48.0 * s } else { 32.0 * s };
        let sep_h = 9.0 * s;
        let pad = 16.0 * s;
        let mut w = 200.0 * s;
        let mut items = items;
        if mobile {
            for it in &mut items {
                it.shortcut.clear();
            }
        }
        for it in &items {
            let sc = if mobile || it.shortcut.is_empty() { 0.0 } else { fonts.measure(font, UI_FONT * s, &it.shortcut) + 28.0 * s };
            // A prominent label is drawn bold, which is wider.
            let label = fonts.measure(font, UI_FONT * s, &it.label) * if it.prominent { 1.15 } else { 1.0 };
            w = w.max(label + sc + pad * 2.0);
        }
        w = w.min(win_w - 8.0 * s).max(40.0 * s);
        let x = x.min(win_w - w - 4.0 * s).max(0.0);
        if mobile {
            let mut tops = Vec::with_capacity(items.len());
            let mut height = 0.0;
            for (i, it) in items.iter().enumerate() {
                if i > 0 && it.separator_before {
                    height += sep_h;
                }
                tops.push(height);
                height += item_h;
            }
            // Prefer below the anchor if the menu fits. Otherwise use the
            // larger side, crossing the anchor only to fit a single row.
            let anchor = y.clamp(0.0, win_h);
            let below = win_h - anchor;
            let full = height + 8.0 * s;
            let above = full > below && anchor > below;
            let space = if above { anchor } else { below };
            let h = full.min(space.max(item_h + 8.0 * s)).min(win_h);
            let y = (if above { anchor - h } else { anchor }).clamp(0.0, win_h - h);
            let rect = Rect::new(x, y, w.min(win_w), h);
            let pad_top = (4.0 * s).min(h / 4.0);
            let max_visible = tops.partition_point(|top| top + item_h <= h - 2.0 * pad_top);
            let mobile = Some(MobileRows { tops, height, offset: 0.0 });
            return Menu { rect, items, hover: None, item_h, sep_h, pad_top, first_visible: 0, max_visible, mobile, panel: None };
        }
        let max_visible = (((win_h - 16.0 * s) / item_h).floor() as usize).clamp(1, 26);
        let visible = items.len().min(max_visible);
        let seps = items.iter().take(visible).filter(|i| i.separator_before).count() as f32;
        let h = visible as f32 * item_h + seps * sep_h + 8.0 * s;
        let y = if y + h > win_h { (y - h).max(0.0) } else { y };
        Menu { rect: Rect::new(x, y, w, h), items, hover: None, item_h, sep_h, pad_top: 4.0 * s, first_visible: 0, max_visible, mobile: None, panel: None }
    }

    fn viewport(&self) -> Rect {
        self.rect.inset(self.pad_top, 0.0, self.pad_top, 0.0)
    }

    fn rows(&self) -> Vec<(usize, Rect)> {
        let mut out = Vec::new();
        if let Some(rows) = &self.mobile {
            let view = self.viewport();
            for (i, &top) in rows.tops.iter().enumerate().skip(self.first_visible) {
                let y = view.y + (top - rows.offset);
                // The separator may be in view even before its row is.
                let gap = if self.items[i].separator_before { self.sep_h } else { 0.0 };
                if y - gap >= view.bottom() {
                    break;
                }
                out.push((i, Rect::new(view.x, y, view.w, self.item_h)));
            }
            return out;
        }
        let mut y = self.rect.y + self.pad_top;
        for (i, it) in self.items.iter().enumerate().skip(self.first_visible).take(self.max_visible) {
            if it.separator_before && i != self.first_visible {
                y += self.sep_h;
            }
            out.push((i, Rect::new(self.rect.x, y, self.rect.w, self.item_h)));
            y += self.item_h;
        }
        out
    }

    pub fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        if let Some(panel) = &self.panel {
            return panel.item_at(x, y);
        }
        if self.mobile.is_some() && !self.viewport().contains(x, y) {
            return None;
        }
        self.rows().into_iter().find(|(_, r)| r.contains(x, y)).map(|(i, _)| i)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.rect.contains(x, y)
    }

    pub fn scroll(&mut self, delta: i32) {
        if self.mobile.is_some() {
            self.scroll_pixels(delta as f32 * self.item_h);
            return;
        }
        let max_first = self.items.len().saturating_sub(self.max_visible);
        self.first_visible = (self.first_visible as i64 + delta as i64).clamp(0, max_first as i64) as usize;
    }

    /// Mobile drag in physical pixels. Positive moves towards the end.
    /// Return whether the menu needs a redraw.
    pub fn scroll_pixels(&mut self, delta: f32) -> bool {
        let view_h = self.viewport().h;
        let Some(rows) = &mut self.mobile else { return false };
        if !delta.is_finite() {
            return false;
        }
        let next = (rows.offset + delta).clamp(0.0, (rows.height - view_h).max(0.0));
        if next == rows.offset {
            return false;
        }
        rows.offset = next;
        self.first_visible = rows.tops.partition_point(|top| top + self.item_h <= next);
        true
    }

    /// Keep a keyboard highlight or the initial selection in view.
    pub fn reveal(&mut self, i: usize) {
        if let Some(rows) = &self.mobile {
            let top = rows.tops[i];
            let spare = self.viewport().h - self.item_h;
            let target = if spare < 0.0 { top - spare / 2.0 } else { rows.offset.clamp(top - spare, top) };
            self.scroll_pixels(target - rows.offset);
        } else if i < self.first_visible {
            self.first_visible = i;
        } else if i >= self.first_visible + self.max_visible {
            self.first_visible = i + 1 - self.max_visible;
        }
    }

    /// Keyboard navigation: move the highlight, skipping disabled items.
    pub fn step(&mut self, down: bool) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        let mut cur = self.hover.unwrap_or(if down { n - 1 } else { 0 });
        for _ in 0..n {
            cur = if down { (cur + 1) % n } else { (cur + n - 1) % n };
            if self.items[cur].enabled {
                break;
            }
        }
        self.hover = Some(cur);
        self.reveal(cur);
    }

    /// Every pixel `draw` can touch: the box and its shadow.
    pub fn paint_bounds(&self, s: f32) -> Rect {
        let shadow = popup_shadow(self.rect, s);
        let (x, y) = (self.rect.x.min(shadow.x), self.rect.y.min(shadow.y));
        Rect::new(x, y, self.rect.right().max(shadow.right()) - x, self.rect.bottom().max(shadow.bottom()) - y)
    }

    pub fn draw(&self, sheet: &mut Sheet, fonts: &FontContext, font: FontId, bold: FontId, s: f32) {
        if let Some(panel) = &self.panel {
            return panel.draw(self, sheet, fonts, font, bold, s);
        }
        let p = pal();
        let r = self.rect;
        draw_popup_box(sheet, r, s);
        let size = UI_FONT * s;
        let m = fonts.metrics(font, size);
        let view = self.viewport();
        let right = if self.mobile.is_some() { 8.0 * s } else { 4.0 * s };
        if self.mobile.is_some() {
            sheet.push_clip(view.inset(0.0, right, 0.0, 0.0));
        }
        for (i, row) in self.rows() {
            let it = &self.items[i];
            if it.separator_before && i != 0 && (self.mobile.is_some() || i != self.first_visible) {
                sheet.fill_rect(Rect::new(r.x + 8.0 * s, row.y - self.sep_h / 2.0, r.w - 16.0 * s, 1.0), p.separator);
            }
            if self.hover == Some(i) && it.enabled {
                sheet.fill_rounded_rect(row.inset(0.0, right, 0.0, 4.0 * s), 8.0 * s, p.hover_bg);
            }
            let baseline = row.y + (row.h + m.ascent - m.descent) / 2.0;
            let prominent = it.prominent && it.enabled;
            let color = if prominent {
                p.accent
            } else if it.enabled {
                p.text
            } else {
                p.text_disabled
            };
            sheet.draw_text(fonts, if prominent { bold } else { font }, size, &it.label, r.x + 16.0 * s, baseline, color);
            if !it.shortcut.is_empty() {
                let w = fonts.measure(font, size, &it.shortcut);
                sheet.draw_text(fonts, font, size, &it.shortcut, r.right() - 16.0 * s - w, baseline, p.text_muted);
            }
        }
        if let Some(rows) = &self.mobile {
            sheet.pop_clip();
            if let Some(bar) = PageScrollbar::new(view, s, rows.height, view.h, rows.offset) {
                let thumb = Rect::new(r.right() - 6.0 * s, bar.thumb.y, 3.0 * s, bar.thumb.h);
                sheet.fill_rounded_rect(thumb, thumb.w / 2.0, p.scroll_thumb);
            }
        } else if self.items.len() > self.max_visible {
            let hint = if self.first_visible + self.max_visible < self.items.len() { "▼" } else { "▲" };
            sheet.draw_text(fonts, font, size * 0.8, hint, r.right() - 16.0 * s, r.bottom() - 6.0 * s, p.text_muted);
        }
    }
}

/// Every pixel the soft shadow of a popup box (menus, the suggestion list) can touch.
pub fn popup_shadow(r: Rect, s: f32) -> Rect {
    let d = 24.0 * s;
    Rect::new(r.x - d, r.y - d, r.w + 2.0 * d, r.h + 2.0 * d + 4.0 * s)
}

/// The box of a popup with its shadow and hairline.
pub fn draw_popup_box(sheet: &mut Sheet, r: Rect, s: f32) {
    let p = pal();
    let radius = POPUP_RADIUS * s;
    sheet.shadow(r, radius, 3.0 * s, 12.0 * s, p.shadow);
    sheet.fill_rounded_rect(r, radius, p.menu_bg);
    sheet.border(r, radius, 1.0, p.separator);
}

/// Window geometry in physical pixels for a UI scale `s`.
#[derive(Debug, Clone, Copy)]
pub struct Chrome {
    pub s: f32,
    pub width: f32,
    pub height: f32,
    pub find_open: bool,
    pub fullscreen: bool,
    /// The devtools pane is shown below the page.
    pub devtools_open: bool,
    pub bookmarks_bar: bool,
    /// The tab strip is the title bar: it holds the window buttons.
    pub title_bar: bool,
    /// A prompt bar (save download as…) is shown above the page.
    pub prompt_open: bool,
    /// The cookie-dialog indicator is shown at the right of the URL field.
    pub consent_icon: bool,
    /// Touch layout: URL bar on top, buttons in a bottom bar, no tab strip.
    pub mobile: bool,
}

pub const MOBILE_TOP_H: f32 = 52.0;
pub const MOBILE_BOTTOM_H: f32 = 52.0;
/// Mobile find bar: row height and the width of its touch buttons.
pub const MOBILE_FIND_H: f32 = 52.0;
pub const MOBILE_FIND_BTN: f32 = 44.0;
/// Width reserved for the "n of m" counter in the mobile find bar.
pub const MOBILE_FIND_COUNT: f32 = 78.0;

impl Chrome {
    pub fn tab_bar(&self) -> Rect {
        if self.fullscreen || self.mobile {
            return Rect::new(0.0, 0.0, self.width, 0.0);
        }
        Rect::new(0.0, 0.0, self.width, TAB_H * self.s)
    }

    pub fn toolbar(&self) -> Rect {
        if self.fullscreen {
            return Rect::new(0.0, 0.0, self.width, 0.0);
        }
        let h = if self.mobile { MOBILE_TOP_H } else { TOOLBAR_H };
        Rect::new(0.0, self.tab_bar().bottom(), self.width, h * self.s)
    }

    /// Mobile bottom button bar (zero height elsewhere).
    pub fn bottom_bar(&self) -> Rect {
        if !self.mobile || self.fullscreen {
            return Rect::new(0.0, self.height, self.width, 0.0);
        }
        let h = MOBILE_BOTTOM_H * self.s;
        Rect::new(0.0, self.height - h, self.width, h)
    }

    pub fn bookmarks_bar(&self) -> Rect {
        let h = if self.bookmarks_bar && !self.fullscreen && !self.mobile { BOOKMARKS_H * self.s } else { 0.0 };
        Rect::new(0.0, self.toolbar().bottom(), self.width, h)
    }

    pub fn progress_bar(&self) -> Rect {
        let t = self.toolbar();
        Rect::new(0.0, t.bottom() - PROGRESS_H * self.s, self.width, PROGRESS_H * self.s)
    }

    pub fn find_bar(&self) -> Rect {
        let h = if self.find_open { (if self.mobile { MOBILE_FIND_H } else { FIND_H }) * self.s } else { 0.0 };
        Rect::new(0.0, self.bookmarks_bar().bottom(), self.width, h)
    }

    pub fn prompt_bar(&self) -> Rect {
        let h = if self.prompt_open { PROMPT_H * self.s } else { 0.0 };
        Rect::new(0.0, self.find_bar().bottom(), self.width, h)
    }

    /// The minimize, maximize and close buttons (empty without a title bar of our own).
    pub fn caption_buttons(&self) -> [Rect; 3] {
        let bar = self.tab_bar();
        let w = if self.title_bar { CAPTION_W * self.s } else { 0.0 };
        let h = if self.title_bar { bar.h } else { 0.0 };
        [3.0, 2.0, 1.0].map(|i| Rect::new(bar.right() - i * w, bar.y, w, h))
    }

    /// The part of the tab strip the tabs may take.
    pub fn tab_strip(&self) -> Rect {
        let bar = self.tab_bar();
        // Next to the window buttons some room stays free to drag the window by.
        let end = if self.title_bar { self.caption_buttons()[0].x - 40.0 * self.s } else { bar.right() };
        Rect::new(bar.x, bar.y, (end - bar.x).max(1.0), bar.h)
    }

    /// The devtools pane (zero height when closed) at the bottom.
    pub fn devtools_pane(&self) -> Rect {
        let h = if self.devtools_open { (DEVTOOLS_H * self.s).min(self.height * 0.6) } else { 0.0 };
        let bottom = if self.mobile { self.bottom_bar().y } else { self.height };
        Rect::new(0.0, bottom - h, self.width, h)
    }

    /// Header row of the devtools pane (panel tabs).
    pub fn devtools_header(&self) -> Rect {
        let p = self.devtools_pane();
        Rect::new(p.x, p.y, p.w, (26.0 * self.s).min(p.h))
    }

    /// Panel tab buttons in the devtools header (Console, Elements,
    /// Network) and the close button.
    pub fn devtools_tab(&self, i: usize) -> Rect {
        let h = self.devtools_header();
        let w = 86.0 * self.s;
        Rect::new(h.x + 6.0 * self.s + i as f32 * (w + 4.0 * self.s), h.y + 2.0 * self.s, w, h.h - 4.0 * self.s)
    }

    pub fn devtools_close(&self) -> Rect {
        let h = self.devtools_header();
        Rect::new(h.right() - 28.0 * self.s, h.y + 2.0 * self.s, 24.0 * self.s, h.h - 4.0 * self.s)
    }

    /// The devtools content below the header.
    pub fn devtools_body(&self) -> Rect {
        let p = self.devtools_pane();
        let h = self.devtools_header();
        Rect::new(p.x, h.bottom(), p.w, (p.bottom() - h.bottom()).max(0.0))
    }

    /// Console actions remain visible above the scrolling log.
    pub fn console_toolbar(&self) -> Rect {
        let body = self.devtools_body();
        Rect::new(body.x, body.y, body.w, 28.0 * self.s)
    }

    /// Shared paint/hit-test rectangle for copying the current tab's log.
    pub fn console_copy_all(&self) -> Rect {
        let toolbar = self.console_toolbar();
        let width = (90.0 * self.s).min((toolbar.w - 12.0 * self.s).max(0.0));
        Rect::new(toolbar.right() - width - 6.0 * self.s, toolbar.y + 2.0 * self.s, width, toolbar.h - 4.0 * self.s)
    }

    /// Elements actions use the same fixed toolbar as Console.
    pub fn elements_toolbar(&self) -> Rect {
        self.console_toolbar()
    }

    pub fn elements_copy_all(&self) -> Rect {
        self.console_copy_all()
    }

    /// The console input line at the bottom of the pane.
    pub fn console_input(&self) -> Rect {
        let p = self.devtools_pane();
        let h = 26.0 * self.s;
        Rect::new(p.x + 6.0 * self.s, p.bottom() - h - 4.0 * self.s, p.w - 12.0 * self.s, h)
    }

    pub fn page_area(&self) -> Rect {
        let top = self.prompt_bar().bottom();
        let bottom = self.devtools_pane().y;
        Rect::new(0.0, top, self.width.max(1.0), (bottom - top).max(1.0))
    }

    pub fn button_rect(&self, b: ToolButton) -> Rect {
        let s = self.s;
        if self.mobile {
            return match ToolButton::BOTTOM.iter().position(|x| *x == b) {
                Some(i) => {
                    let bar = self.bottom_bar();
                    let w = bar.w / ToolButton::BOTTOM.len() as f32;
                    Rect::new(bar.x + i as f32 * w, bar.y, w, bar.h)
                }
                None => Rect::new(0.0, 0.0, 0.0, 0.0),
            };
        }
        if b == ToolButton::Tabs {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let t = self.toolbar();
        let y = t.y + (TOOLBAR_H - BUTTON) / 2.0 * s;
        let right = |i: f32| Rect::new(self.width - (BUTTON * (i + 1.0) + 8.0 + i * GAP) * s, y, BUTTON * s, BUTTON * s);
        match b {
            ToolButton::Menu => right(0.0),
            ToolButton::Downloads => right(1.0),
            ToolButton::Star => {
                // Inside the right end of the address field.
                let f = self.url_field();
                let d = f.h - 6.0 * s;
                Rect::new(f.right() - d - 5.0 * s, f.y + 3.0 * s, d, d)
            }
            _ => {
                let i = ToolButton::LEFT.iter().position(|x| *x == b).unwrap_or(0) as f32;
                Rect::new((8.0 + i * (BUTTON + GAP)) * s, y, BUTTON * s, BUTTON * s)
            }
        }
    }

    pub fn url_field(&self) -> Rect {
        let s = self.s;
        if self.mobile {
            let t = self.toolbar();
            let h = 40.0 * s;
            return Rect::new(8.0 * s, t.y + (MOBILE_TOP_H * s - h) / 2.0, (self.width - 16.0 * s).max(60.0 * s), h);
        }
        let x = self.button_rect(ToolButton::Home).right() + 8.0 * s;
        let right = self.button_rect(ToolButton::Downloads).x - 10.0 * s;
        let t = self.toolbar();
        Rect::new(x, t.y + (TOOLBAR_H - BUTTON) / 2.0 * s, (right - x).max(60.0 * s), BUTTON * s)
    }

    /// The security indicator inside the URL field.
    pub fn security_icon(&self) -> Rect {
        let f = self.url_field();
        Rect::new(f.x + 8.0 * self.s, f.y, 24.0 * self.s, f.h)
    }

    /// The cookie-dialog indicator inside the URL field (right end).
    pub fn consent_icon_rect(&self) -> Rect {
        let f = self.url_field();
        // The bookmark star takes the right end of the field.
        let end = if self.mobile { self.star_rect().x } else { self.button_rect(ToolButton::Star).x };
        Rect::new(end - 30.0 * self.s, f.y, 26.0 * self.s, f.h)
    }

    /// Mobile: the bookmark star at the right end of the URL field (an
    /// empty rect on desktop, where it is a toolbar button).
    pub fn star_rect(&self) -> Rect {
        if !self.mobile {
            return Rect::new(0.0, 0.0, 0.0, 0.0);
        }
        let f = self.url_field();
        let w = 44.0 * self.s;
        Rect::new(f.right() - w, f.y, w, f.h)
    }

    /// The editable text area of the URL field (after the indicator).
    pub fn url_text(&self) -> Rect {
        let f = self.url_field();
        let x = self.security_icon().right() + 2.0 * self.s;
        let right = if self.consent_icon {
            self.consent_icon_rect().x - 2.0 * self.s
        } else if self.mobile {
            self.star_rect().x - 2.0 * self.s
        } else {
            self.button_rect(ToolButton::Star).x - 4.0 * self.s
        };
        Rect::new(x, f.y, (right - x).max(10.0), f.h)
    }

    /// Tab rects for tabs with the given pinned flags, plus the "+" rect.
    pub fn tab_rects(&self, pinned: &[bool]) -> (Vec<Rect>, Rect) {
        tabstrip::layout(self.tab_strip(), self.s, pinned)
    }

    pub fn tab_close_rect(&self, tab: Rect) -> Rect {
        tabstrip::close_rect(tab, self.s)
    }

    pub fn find_field(&self) -> Rect {
        let s = self.s;
        let f = self.find_bar();
        if self.mobile {
            let x = 8.0 * s;
            let right = self.find_count_x() - 8.0 * s;
            return Rect::new(x, f.y + 6.0 * s, (right - x).max(40.0 * s), f.h - 12.0 * s);
        }
        Rect::new(8.0 * s, f.y + 5.0 * s, 260.0 * s, f.h - 10.0 * s)
    }

    /// Previous (0) and next (1) match buttons.
    pub fn find_button(&self, i: usize) -> Rect {
        let s = self.s;
        if self.mobile {
            // Right-aligned: [field][count][prev][next][close].
            let f = self.find_bar();
            let w = MOBILE_FIND_BTN * s;
            let close = self.find_close();
            return Rect::new(close.x - w * (2.0 - i as f32), f.y, w, f.h);
        }
        let f = self.find_field();
        Rect::new(f.right() + 8.0 * s + i as f32 * 30.0 * s, f.y, 26.0 * s, f.h)
    }

    pub fn find_close(&self) -> Rect {
        let s = self.s;
        let f = self.find_bar();
        if self.mobile {
            let w = MOBILE_FIND_BTN * s;
            return Rect::new(self.width - w - 4.0 * s, f.y, w, f.h);
        }
        Rect::new(self.width - 34.0 * s, f.y + 5.0 * s, 26.0 * s, f.h - 10.0 * s)
    }

    /// Left edge of the "n of m" counter.
    pub fn find_count_x(&self) -> f32 {
        let s = self.s;
        if self.mobile {
            let w = MOBILE_FIND_BTN * s;
            return self.find_close().x - 2.0 * w - MOBILE_FIND_COUNT * s;
        }
        self.find_button(1).right() + 12.0 * s
    }

    /// Text field and buttons of the prompt bar: (field, ok, cancel).
    pub fn prompt_controls(&self) -> (Rect, Rect, Rect) {
        let s = self.s;
        let b = self.prompt_bar();
        let bw = 80.0 * s;
        let cancel = Rect::new(b.right() - bw - 10.0 * s, b.y + 6.0 * s, bw, b.h - 12.0 * s);
        let ok = Rect::new(cancel.x - bw - 8.0 * s, cancel.y, bw, cancel.h);
        let fx = 150.0 * s;
        let field = Rect::new(fx, cancel.y, (ok.x - 10.0 * s - fx).max(40.0 * s), cancel.h);
        (field, ok, cancel)
    }
}

/// Baseline that vertically centres text of `size` in `rect`.
pub fn baseline_in(fonts: &FontContext, font: FontId, size: f32, rect: Rect) -> f32 {
    let m = fonts.metrics(font, size);
    rect.y + (rect.h + m.ascent - m.descent) / 2.0
}

/// Truncate `text` with an ellipsis so it fits in `max_w`.
pub fn ellipsize(fonts: &FontContext, font: FontId, size: f32, text: &str, max_w: f32) -> String {
    if fonts.measure(font, size, text) <= max_w {
        return text.to_string();
    }
    let ell_w = fonts.measure(font, size, "…");
    // Binary search on the char count (long URLs).
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let end = chars.get(mid).map(|(i, _)| *i).unwrap_or(text.len());
        if fonts.measure(font, size, &text[..end]) + ell_w <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let end = chars.get(lo).map(|(i, _)| *i).unwrap_or(text.len());
    format!("{}…", &text[..end])
}

/// Draw centred text in a rect.
pub fn draw_centered(sheet: &mut Sheet, fonts: &FontContext, font: FontId, size: f32, text: &str, rect: Rect, color: Color) {
    let w = fonts.measure(font, size, text);
    let x = rect.x + (rect.w - w) / 2.0;
    let baseline = baseline_in(fonts, font, size, rect);
    sheet.draw_text(fonts, font, size, text, x, baseline, color);
}

/// A text field (URL bar / find bar) rendering description.
pub struct FieldView<'a> {
    pub rect: Rect,
    /// Where the text goes (inside `rect`).
    pub text_rect: Option<Rect>,
    pub text: &'a str,
    pub caret: usize,
    pub selection: Option<(usize, usize)>,
    pub focused: bool,
    pub placeholder: &'a str,
    /// Unfocused URL display: dim everything but this byte range (host).
    pub emphasis: Option<(usize, usize)>,
}

impl<'a> FieldView<'a> {
    pub fn new(rect: Rect, text: &'a str, caret: usize, selection: Option<(usize, usize)>, focused: bool, placeholder: &'a str) -> FieldView<'a> {
        FieldView { rect, text_rect: None, text, caret, selection, focused, placeholder, emphasis: None }
    }
}

/// Inner text area of a field.
pub fn field_inner(v: &FieldView, s: f32) -> Rect {
    match v.text_rect {
        Some(r) => r,
        None => {
            let pad = 14.0 * s;
            Rect::new(v.rect.x + pad, v.rect.y, (v.rect.w - 2.0 * pad).max(0.0), v.rect.h)
        }
    }
}

/// Horizontal scroll of a field's text so the caret stays visible.
pub fn field_shift(fonts: &FontContext, font: FontId, s: f32, v: &FieldView) -> f32 {
    let inner = field_inner(v, s);
    let size = UI_FONT * s;
    let caret_x = fonts.measure(font, size, &v.text[..v.caret.min(v.text.len())]);
    if v.focused && caret_x > inner.w - 2.0 * s {
        caret_x - inner.w + 2.0 * s
    } else {
        0.0
    }
}

/// Draw an editable text field; returns the x where the text starts (for
/// hit testing) and the horizontal shift applied.
pub fn draw_field(sheet: &mut Sheet, fonts: &FontContext, font: FontId, s: f32, v: &FieldView) -> (f32, f32) {
    let p = pal();
    let r = v.rect;
    let radius = 11.0 * s;
    sheet.fill_rounded_rect(r, radius, p.field_bg);
    let (width, line) = if v.focused { ((1.25 * s).max(1.0), p.accent) } else { (1.0, p.separator) };
    sheet.border(r, radius, width, line);
    let inner = field_inner(v, s);
    let size = UI_FONT * s;
    let baseline = baseline_in(fonts, font, size, r);
    let m = fonts.metrics(font, size);
    let caret_x = fonts.measure(font, size, &v.text[..v.caret.min(v.text.len())]);
    let shift = field_shift(fonts, font, s, v);
    sheet.push_clip(inner);
    if let Some((a, b)) = v.selection {
        let x0 = fonts.measure(font, size, &v.text[..a.min(v.text.len())]);
        let x1 = fonts.measure(font, size, &v.text[..b.min(v.text.len())]);
        sheet.fill_rect(Rect::new(inner.x - shift + x0, baseline - m.ascent, x1 - x0, m.ascent + m.descent), p.selection);
    }
    if v.text.is_empty() {
        sheet.draw_text(fonts, font, size, v.placeholder, inner.x, baseline, p.text_muted);
    } else if let (Some((a, b)), false) = (v.emphasis, v.focused) {
        // scheme://  host  /path — the host stands out.
        let (a, b) = (a.min(v.text.len()), b.min(v.text.len()));
        let mut x = inner.x - shift;
        x += sheet.draw_text(fonts, font, size, &v.text[..a], x, baseline, p.text_muted);
        x += sheet.draw_text(fonts, font, size, &v.text[a..b], x, baseline, p.text);
        sheet.draw_text(fonts, font, size, &v.text[b..], x, baseline, p.text_muted);
    } else {
        sheet.draw_text(fonts, font, size, v.text, inner.x - shift, baseline, p.text);
    }
    if v.focused && v.selection.is_none() {
        sheet.fill_rect(Rect::new(inner.x - shift + caret_x, baseline - m.ascent, 1.0_f32.max(s.round()), m.ascent + m.descent), p.text);
    }
    sheet.pop_clip();
    (inner.x, shift)
}

/// Draw a toolbar button.
pub fn draw_button(sheet: &mut Sheet, s: f32, rect: Rect, icon: Icon, enabled: bool, hover: f32, color: Option<Color>) {
    let p = pal();
    if hover > 0.0 && enabled {
        sheet.fill_rounded_rect(rect, (RADIUS * s).min(rect.h / 2.0), faded(p.hover_bg, hover));
    }
    let c = color.unwrap_or(if !enabled { p.text_disabled } else { blend(p.text_muted, p.text, hover) });
    draw_icon(sheet, icon, rect, 18.0 * s, c);
}

/// `c` with `t` (0..1) of its opacity.
pub fn faded(c: Color, t: f32) -> Color {
    c.with_alpha((c.a as f32 * t.clamp(0.0, 1.0)).round() as u8)
}

/// From `a` to `b` by `t` (0..1).
pub fn blend(a: Color, b: Color, t: f32) -> Color {
    let l = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }
}

/// Indeterminate progress animation.
pub fn draw_progress(sheet: &mut Sheet, rect: Rect, t: f32) {
    let p = pal();
    sheet.fill_rect(rect, p.accent.with_alpha(60));
    let seg = rect.w * 0.3;
    let x = rect.x + ((t % 1.0) * (rect.w + seg)) - seg;
    let r = Rect::new(x.max(rect.x), rect.y, (x + seg).min(rect.right()) - x.max(rect.x), rect.h);
    if r.w > 0.0 {
        sheet.fill_rect(r, p.accent);
    }
}

/// A loading spinner: a ring of dots fading around the circle.
pub fn draw_spinner(sheet: &mut Sheet, center: (f32, f32), radius: f32, t: f32, color: Color) {
    const DOTS: usize = 8;
    let head = (t * DOTS as f32).floor() as usize;
    let dot = (radius * 0.32).max(1.0);
    for i in 0..DOTS {
        let a = i as f32 / DOTS as f32 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
        let age = (head + DOTS - i) % DOTS;
        let alpha = (255.0 * (1.0 - age as f32 / DOTS as f32)).max(40.0) as u8;
        let (x, y) = (center.0 + a.cos() * (radius - dot), center.1 + a.sin() * (radius - dot));
        sheet.fill_rounded_rect(Rect::new(x - dot, y - dot, dot * 2.0, dot * 2.0), dot, color.with_alpha(alpha));
    }
}

/// How many of the 48 pieces of the downloads ring are lit at `fraction`.
pub fn ring_lit(fraction: f32) -> u32 {
    (0..48).take_while(|&i| (i as f32 / 48.0) < fraction).count() as u32
}

/// Shared device-pixel geometry for painting and interacting with the page
/// scrollbar. Scroll positions and the range remain in CSS pixels.
#[derive(Debug, Clone, Copy)]
pub struct PageScrollbar {
    pub track: Rect,
    pub thumb: Rect,
    pub max_scroll: f32,
}

impl PageScrollbar {
    pub fn new(area: Rect, s: f32, content_h: f32, viewport_h: f32, scroll_y: f32) -> Option<Self> {
        if !content_h.is_finite() || !viewport_h.is_finite() || content_h <= viewport_h || viewport_h <= 0.0 || area.h <= 0.0 {
            return None;
        }
        let thumb_h = (area.h * viewport_h / content_h).round().max(20.0 * s).min(area.h); // Whole pixels: a sharp end.
        let max_scroll = content_h - viewport_h;
        let thumb_y = (area.y + (scroll_y / max_scroll).clamp(0.0, 1.0) * (area.h - thumb_h)).round();
        let w = SCROLLBAR_W * s;
        let track = Rect::new(area.right() - w - 4.0 * s, area.y, w + 4.0 * s, area.h);
        let thumb = Rect::new(track.x + 2.0 * s, thumb_y, w, thumb_h);
        Some(Self { track, thumb, max_scroll })
    }

    /// Position the thumb's top at `y` (device px), clamped to both ends.
    pub fn scroll_at(&self, y: f32) -> f32 {
        let travel = self.track.h - self.thumb.h;
        if travel <= 0.0 { return 0.0; }
        ((y - self.track.y) / travel).clamp(0.0, 1.0) * self.max_scroll
    }
}

/// The page's own scrollbar: a grey that shows on light and dark pages.
pub const PAGE_THUMB: Color = Color::rgba(0x80, 0x80, 0x80, 170);

/// Vertical scrollbar for the page area.
pub fn draw_scrollbar(sheet: &mut Sheet, area: Rect, s: f32, content_h: f32, viewport_h: f32, scroll_y: f32) {
    if let Some(bar) = PageScrollbar::new(area, s, content_h, viewport_h, scroll_y) {
        sheet.fill_rounded_rect(bar.thumb, bar.thumb.w / 2.0, PAGE_THUMB);
    }
}

/// Byte range of the host in a URL string (for emphasis).
pub fn host_range(url: &str) -> Option<(usize, usize)> {
    let start = url.find("://")? + 3;
    let rest = &url[start..];
    let end = rest.find(['/', '?', '#']).map(|i| start + i).unwrap_or(url.len());
    // Skip credentials.
    let start = url[start..end].rfind('@').map(|i| start + i + 1).unwrap_or(start);
    Some((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chrome() -> Chrome {
        Chrome { s: 2.0, width: 1600.0, height: 1000.0, find_open: true, fullscreen: false, devtools_open: false, bookmarks_bar: false, title_bar: false, prompt_open: false, consent_icon: false, mobile: false }
    }

    #[test]
    fn empty_page_uses_void_on_android_in_both_themes() {
        assert_eq!(unpainted_page_bg(&LIGHT, true), VOID);
        assert_eq!(unpainted_page_bg(&DARK, true), VOID);
        assert_eq!(unpainted_page_bg(&LIGHT, false), LIGHT.page_bg);
        assert_eq!(unpainted_page_bg(&DARK, false), DARK.page_bg);
    }

    #[test]
    fn mobile_geometry() {
        let s = 2.625;
        let c = Chrome { s, width: 1080.0, height: 2000.0, mobile: true, find_open: false, ..chrome() };
        assert_eq!(c.tab_bar().h, 0.0);
        assert_eq!(c.toolbar().y, 0.0);
        let f = c.url_field();
        assert!(f.y >= c.toolbar().y && f.bottom() <= c.toolbar().bottom() && f.w > 0.8 * c.width);
        let bb = c.bottom_bar();
        assert_eq!(bb.bottom(), c.height);
        let mut rects = Vec::new();
        for b in ToolButton::BOTTOM {
            let r = c.button_rect(b);
            assert!(r.x >= bb.x && r.right() <= bb.right() + 0.01 && r.y >= bb.y && r.bottom() <= bb.bottom() + 0.01);
            assert!(r.w >= 48.0 * s - 0.01 && r.h >= 48.0 * s - 0.01, "{b:?} {r:?}");
            rects.push(r);
        }
        for (i, a) in rects.iter().enumerate() {
            for b in &rects[i + 1..] {
                assert!(a.right() <= b.x + 0.01 || b.right() <= a.x + 0.01);
            }
        }
        assert_eq!(c.button_rect(ToolButton::Star).w, 0.0);
        assert_eq!(c.button_rect(ToolButton::Downloads).w, 0.0);
        let area = c.page_area();
        assert!(area.y >= c.toolbar().bottom() && area.bottom() <= bb.y + 0.01);
        let d = Chrome { devtools_open: true, ..c };
        assert_eq!(d.devtools_pane().bottom(), bb.y);
        // Desktop never shows Tabs.
        assert_eq!(chrome().button_rect(ToolButton::Tabs).w, 0.0);
    }

    #[test]
    fn mobile_star_sits_inside_the_url_field() {
        let s = 2.625;
        let c = Chrome { s, width: 1080.0, height: 2000.0, mobile: true, find_open: false, ..chrome() };
        let (f, star) = (c.url_field(), c.star_rect());
        assert!(star.w >= 40.0 * s && star.h >= 40.0 * s - 0.01, "{star:?}");
        assert!(star.x >= f.x && star.right() <= f.right() + 0.01 && star.y >= f.y && star.bottom() <= f.bottom() + 0.01);
        assert!(star.contains(star.x + 1.0, star.y + 1.0) && !star.contains(f.x + 5.0, f.y + 5.0));
        // The text never runs under the star, with or without the cookie icon.
        assert!(c.url_text().right() <= star.x);
        let k = Chrome { consent_icon: true, ..c };
        assert!(k.consent_icon_rect().right() <= star.x + 0.01);
        assert!(k.url_text().right() <= k.consent_icon_rect().x);
        // Desktop keeps the toolbar button.
        assert_eq!(chrome().star_rect().w, 0.0);
        assert!(chrome().button_rect(ToolButton::Star).w > 0.0);
    }

    #[test]
    fn mobile_find_bar_is_touch_sized_and_fits() {
        let s = 2.625;
        for width in [945.0, 1080.0] {
            let c = Chrome { s, width, height: 2000.0, mobile: true, find_open: true, ..chrome() };
            let bar = c.find_bar();
            assert_eq!(bar.y, c.toolbar().bottom(), "directly under the URL bar");
            assert!(c.page_area().y >= bar.bottom());
            let (prev, next, close, field) = (c.find_button(0), c.find_button(1), c.find_close(), c.find_field());
            for r in [prev, next, close] {
                assert!(r.w >= 44.0 * s - 0.01 && r.h >= 44.0 * s - 0.01, "{r:?}");
                assert!(r.x >= 0.0 && r.right() <= width + 0.01 && r.y >= bar.y && r.bottom() <= bar.bottom() + 0.01);
            }
            assert!(prev.right() <= next.x + 0.01 && next.right() <= close.x + 0.01);
            assert!(field.h >= 36.0 * s && field.right() <= c.find_count_x() && c.find_count_x() < prev.x);
            assert!(field.w > 120.0 * s, "field {field:?}");
            // Hit testing: every control is hit only by itself.
            assert!(next.contains(next.x + 3.0, next.y + 3.0) && !prev.contains(next.x + 3.0, next.y + 3.0));
        }
        // Desktop geometry is unchanged.
        let d = chrome();
        assert_eq!(d.find_bar().h, 2.0 * FIND_H);
        assert_eq!(d.find_field().w, 520.0);
    }

    #[test]
    fn geometry() {
        let c = chrome();
        assert_eq!(c.tab_bar().h, 2.0 * TAB_H);
        assert_eq!(c.toolbar().y, 2.0 * TAB_H);
        assert_eq!(c.find_bar().h, 2.0 * FIND_H);
        let area = c.page_area();
        assert_eq!(area.y, 2.0 * (TAB_H + TOOLBAR_H + FIND_H));
        assert_eq!(area.bottom(), 1000.0);
        // Our own title bar: the tabs and "+" stay clear of the window buttons.
        let own = Chrome { title_bar: true, ..c };
        let [min, max, close] = own.caption_buttons();
        assert!(min.right() == max.x && max.right() == close.x && close.right() == own.width);
        assert!(own.tab_rects(&[false; 40]).1.right() < min.x);
        assert_eq!(c.caption_buttons()[0].w, 0.0);
        let (tabs, plus) = c.tab_rects(&[false, false, false]);
        assert_eq!(tabs.len(), 3);
        assert!(plus.x > tabs[2].x);
        assert!(c.url_field().w > 100.0);
        assert!(c.url_text().x > c.security_icon().right() - 1.0);
        assert!(c.button_rect(ToolButton::Star).right() < c.button_rect(ToolButton::Downloads).x);
        let (field, star) = (c.url_field(), c.button_rect(ToolButton::Star));
        assert!(star.x > field.x && star.right() < field.right() && c.url_text().right() < star.x);
        let fs = Chrome { fullscreen: true, ..c };
        assert_eq!(fs.page_area().y, 2.0 * FIND_H);
        assert_eq!(fs.page_area().bottom(), 1000.0);
        let co = Chrome { devtools_open: true, ..c };
        assert_eq!(co.devtools_pane().h, 520.0);
        assert_eq!(co.page_area().bottom(), 1000.0 - 520.0);
        assert!(co.console_input().y > co.devtools_pane().y);
        assert!(co.devtools_body().y >= co.devtools_header().bottom());
        let bb = Chrome { bookmarks_bar: true, prompt_open: true, find_open: false, ..c };
        assert_eq!(bb.bookmarks_bar().h, 2.0 * BOOKMARKS_H);
        assert_eq!(bb.page_area().y, 2.0 * (TAB_H + TOOLBAR_H + BOOKMARKS_H + PROMPT_H));
        let (f, ok, cancel) = bb.prompt_controls();
        assert!(f.right() < ok.x && ok.right() < cancel.x);
    }

    #[test]
    fn hosts() {
        assert_eq!(host_range("https://example.com/a"), Some((8, 19)));
        assert_eq!(host_range("https://u:p@example.com"), Some((12, 23)));
        assert_eq!(host_range("about:home"), None);
    }

    #[test]
    fn menu_keyboard_skips_disabled() {
        let fonts = FontContext::new();
        let font = fonts.select(rabbithole_engine::gfx::Family::Sans, 400, false);
        let items = vec![MenuItem::new("a", Action::Back), MenuItem::new("b", Action::Forward).disabled(true), MenuItem::new("c", Action::Reload)];
        let mut m = Menu::new(0.0, 0.0, items, 1.0, &fonts, font, 800.0, 600.0, false);
        m.step(true);
        assert_eq!(m.hover, Some(0));
        m.step(true);
        assert_eq!(m.hover, Some(2));
        m.step(false);
        assert_eq!(m.hover, Some(0));
    }

    #[test]
    fn mobile_menu_rows_are_touch_sized_and_hit_test_matches() {
        let fonts = FontContext::new();
        let font = fonts.select(rabbithole_engine::gfx::Family::Sans, 400, false);
        let mk = || vec![MenuItem::new("a", Action::Back).key("Ctrl+A"), MenuItem::new("b", Action::Forward), MenuItem::new("c", Action::Reload)];
        let d = Menu::new(10.0, 10.0, mk(), 2.0, &fonts, font, 800.0, 600.0, false);
        assert_eq!(d.item_h, 64.0);
        assert!(d.items[0].shortcut == "Ctrl+A");
        let m = Menu::new(10.0, 10.0, mk(), 2.0, &fonts, font, 800.0, 1200.0, true);
        assert!(m.item_h >= 96.0);
        assert!(m.items.iter().all(|i| i.shortcut.is_empty()));
        let rows = m.rows();
        assert_eq!(rows.len(), 3);
        for (i, r) in &rows {
            assert!(r.h >= 96.0);
            assert_eq!(m.item_at(r.x + 1.0, r.y + 1.0), Some(*i));
            assert_eq!(m.item_at(r.x + r.w / 2.0, r.bottom() - 1.0), Some(*i));
        }
        assert!(m.rows()[0].1.y >= m.rect.y + 8.0);
    }

    #[test]
    fn mobile_menu_drag_tracks_physical_pixels_and_separator_gaps() {
        let fonts = FontContext::new();
        let font = fonts.select(rabbithole_engine::gfx::Family::Sans, 400, false);
        let items = vec![MenuItem::new("Row", Action::Back).sep(); 32];
        let mut m = Menu::new(900.0, 1800.0, items, 2.625, &fonts, font, 1080.0, 2000.0, true);
        let frame = m.rect;
        assert!(frame.y >= 0.0 && frame.bottom() == 1800.0 && frame.right() <= 1080.0);
        let view = m.viewport();
        let x = view.x + 30.0;
        assert_eq!(m.item_at(x, view.y), Some(0));
        assert!(!m.scroll_pixels(-1.0));
        assert!(!m.scroll_pixels(0.0));
        let mut single = m.clone();
        for _ in 0..100 {
            assert!(m.scroll_pixels(0.25));
        }
        single.scroll_pixels(25.0);
        assert_eq!(m.rows(), single.rows());
        assert_eq!(m.rows()[0].1.y, view.y - 25.0);
        let gap = view.y + m.item_h - 25.0;
        assert_eq!(m.item_at(x, gap - 1.0), Some(0));
        assert_eq!(m.item_at(x, gap), None);
        assert_eq!(m.item_at(x, gap + m.sep_h), Some(1));
        assert_eq!(m.item_at(x, view.y - 1.0), None);
        assert_eq!(m.item_at(x, view.bottom()), None);
        // Every row can be brought fully into view, including the last.
        for i in 0..m.items.len() {
            m.reveal(i);
            let (_, row) = m.rows().into_iter().find(|(j, _)| *j == i).unwrap();
            assert!(row.y >= view.y && row.bottom() <= view.bottom());
            assert_eq!(m.item_at(x, row.y), Some(i));
            assert_eq!(m.item_at(x, row.bottom() - 1.0), Some(i));
        }
        assert!(!m.scroll_pixels(10000.0));
        assert_eq!(m.item_at(x, view.bottom() - 1.0), Some(31));
        assert!(m.scroll_pixels(-10000.0));
        assert_eq!(m.rows()[0].1.y, view.y);
        assert_eq!(m.rect, frame);
    }

    #[test]
    fn mobile_select_reveals_initial_and_keyboard_selection() {
        let fonts = FontContext::new();
        let font = fonts.select(rabbithole_engine::gfx::Family::Sans, 400, false);
        let items: Vec<_> = (0..100).map(|i| MenuItem::new("Option", Action::SelectOption(1, i)).disabled(i == 98)).collect();
        let mut m = Menu::new(0.0, 40.0, items.clone(), 1.0, &fonts, font, 320.0, 200.0, true);
        assert_eq!(m.rect.y, 40.0);
        let view = m.viewport();
        m.hover = Some(97);
        m.reveal(97);
        assert_eq!(m.item_at(10.0, view.bottom() - 1.0), Some(97));
        m.step(true);
        assert_eq!(m.hover, Some(99));
        assert_eq!(m.item_at(10.0, view.bottom() - m.item_h), Some(99));
        m.step(true);
        assert_eq!(m.hover, Some(0));
        assert_eq!(m.item_at(10.0, view.y), Some(0));

        let mut d = Menu::new(0.0, 40.0, items, 1.0, &fonts, font, 320.0, 200.0, false);
        d.reveal(97);
        assert_eq!(d.first_visible + d.max_visible, 98);
        assert!(!d.scroll_pixels(50.0));
        d.scroll(-3);
        assert_eq!(d.first_visible + d.max_visible, 95);
    }

    #[test]
    fn mobile_menu_in_less_than_one_row_of_space() {
        let fonts = FontContext::new();
        let font = fonts.select(rabbithole_engine::gfx::Family::Sans, 400, false);
        let items = vec![MenuItem::new("Row", Action::Back); 4];
        let mut m = Menu::new(5.0, 10.0, items, 1.0, &fonts, font, 32.0, 20.0, true);
        assert_eq!(m.rect, Rect::new(0.0, 0.0, 32.0, 20.0));
        assert_eq!(m.item_at(10.0, 10.0), Some(0));
        assert!(m.scroll_pixels(1000.0));
        assert!(!m.scroll_pixels(1.0));
        assert_eq!(m.item_at(10.0, 10.0), Some(3));
        assert_eq!(m.item_at(10.0, -1.0), None);
        assert_eq!(m.item_at(10.0, 20.0), None);
        m.reveal(2);
        assert_eq!(m.item_at(10.0, 10.0), Some(2));
    }

    #[test]
    fn mobile_menu_clips_partial_rows_and_restores_canvas_clip() {
        let fonts = FontContext::new();
        let font = fonts.select(rabbithole_engine::gfx::Family::Sans, 400, false);
        let items = vec![MenuItem::new("Row", Action::Back); 4];
        let mut m = Menu::new(0.0, 0.0, items, 1.0, &fonts, font, 320.0, 100.0, true);
        m.scroll_pixels(24.0);
        let mut canvas = rabbithole_engine::gfx::Canvas::new(320, 120);
        let clip = canvas.clip();
        for (i, inside, padding) in [(0, 6, 2), (2, 94, 97)] {
            m.hover = Some(i);
            let mut sheet = Sheet::default();
            m.draw(&mut sheet, &fonts, font, font, 1.0);
            sheet.replay(&mut canvas, &fonts);
            assert_eq!(canvas.clip(), clip);
            // Sample the highlight left of the text, in either theme.
            let pixel = |y: usize| canvas.data[y * 320 + 12];
            assert_ne!(pixel(inside), pixel(40));
            assert_eq!(pixel(padding), pixel(40));
            assert_eq!(m.item_at(12.0, inside as f32), Some(i));
            assert_eq!(m.item_at(12.0, padding as f32), None);
        }
    }
}
