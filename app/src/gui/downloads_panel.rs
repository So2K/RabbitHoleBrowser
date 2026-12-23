//! The panel under the downloads button: the latest downloads with their
//! progress and buttons. It lives in the main menu's slot, so everything
//! that treats an open menu specially treats it the same way.

use rabbithole_engine::gfx::{FontContext, FontId, Rect};

use super::chrome::{baseline_in, draw_popup_box, ellipsize, pal, Action, Menu, MenuItem, ToolButton, UI_FONT};
use super::icons::{draw_icon, Icon};
use super::pages::{human_size, DownloadRow};
use super::sheet::Sheet;
use super::App;

/// Rows shown; the page lists the rest.
const ROWS: usize = 6;
const WIDTH: f32 = 360.0;
const HEAD: f32 = 44.0;
const ROW: f32 = 58.0;
const FOOT: f32 = 40.0;
const PAD: f32 = 8.0;
const BUTTON: f32 = 28.0;

/// What a click on the panel does to one download (or to all of them).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    Open,
    Show,
    Pause,
    Resume,
    Cancel,
    Retry,
    Remove,
    OpenFolder,
}

impl Verb {
    /// The name `download_action` and `rabbithole://download/` use.
    pub fn name(self) -> &'static str {
        match self {
            Verb::Open => "open",
            Verb::Show => "show",
            Verb::Pause => "pause",
            Verb::Resume => "resume",
            Verb::Cancel => "cancel",
            Verb::Retry => "retry",
            Verb::Remove => "remove",
            Verb::OpenFolder => "open-folder",
        }
    }

    /// The panel stays open after it.
    fn keeps_open(self) -> bool {
        !matches!(self, Verb::Open | Verb::Show | Verb::OpenFolder)
    }

    fn icon(self) -> Icon {
        match self {
            Verb::Open => Icon::Download,
            Verb::Show | Verb::OpenFolder => Icon::Folder,
            Verb::Pause => Icon::Pause,
            Verb::Resume => Icon::Play,
            Verb::Retry => Icon::Reload,
            Verb::Cancel | Verb::Remove => Icon::Close,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Panel {
    rows: Vec<Row>,
    /// The clickable parts, parallel to the menu's items. The first one
    /// under the pointer wins: buttons come before the row they are on.
    hits: Vec<Rect>,
}

#[derive(Debug, Clone)]
struct Row {
    rect: Rect,
    id: u64,
    name: String,
    /// Up to four letters of the file name's extension.
    kind: String,
    detail: String,
    failed: bool,
    /// Bytes loaded, 0..1: only while the download is not finished.
    progress: Option<f32>,
}

impl Panel {
    pub fn item_at(&self, x: f32, y: f32) -> Option<usize> {
        self.hits.iter().position(|r| r.contains(x, y))
    }

    pub fn draw(&self, menu: &Menu, sheet: &mut Sheet, fonts: &FontContext, font: FontId, bold: FontId, s: f32) {
        let p = pal();
        let r = menu.rect;
        draw_popup_box(sheet, r, s);
        let size = UI_FONT * s;
        let small = 11.5 * s;
        let head = Rect::new(r.x + 16.0 * s, r.y, r.w, HEAD * s);
        sheet.draw_text(fonts, bold, 14.0 * s, "Downloads", head.x, baseline_in(fonts, bold, 14.0 * s, head), p.text);
        let hovered = menu.hover.and_then(|h| menu.items.get(h)).map(|i| &i.action);
        if self.rows.is_empty() {
            let line = Rect::new(r.x, r.y + HEAD * s, r.w, ROW * s);
            let text = "No downloads yet";
            let w = fonts.measure(font, size, text);
            sheet.draw_text(fonts, font, size, text, r.x + (r.w - w) / 2.0, baseline_in(fonts, font, size, line), p.text_muted);
        }
        for row in &self.rows {
            let of_row = |a: &Action| matches!(a, Action::Download(_, Some(id)) if *id == row.id);
            if hovered.is_some_and(of_row) {
                sheet.fill_rounded_rect(row.rect, 8.0 * s, p.row_alt);
            }
            let badge = Rect::new(row.rect.x + 8.0 * s, row.rect.y + 11.0 * s, 36.0 * s, 36.0 * s);
            sheet.fill_rounded_rect(badge, 8.0 * s, p.hover_bg);
            if row.kind.is_empty() {
                draw_icon(sheet, Icon::Download, badge, 18.0 * s, p.text_muted);
            } else {
                let ks = 10.0 * s;
                let w = fonts.measure(bold, ks, &row.kind);
                sheet.draw_text(fonts, bold, ks, &row.kind, badge.x + (badge.w - w) / 2.0, baseline_in(fonts, bold, ks, badge), p.text_muted);
            }
            let x = badge.right() + 10.0 * s;
            // Room for the two buttons at the right.
            let room = row.rect.right() - 2.0 * BUTTON * s - 14.0 * s - x;
            let name = ellipsize(fonts, font, size, &row.name, room);
            sheet.draw_text(fonts, font, size, &name, x, row.rect.y + 23.0 * s, if row.failed { p.text_muted } else { p.text });
            let detail = ellipsize(fonts, font, small, &row.detail, room);
            sheet.draw_text(fonts, font, small, &detail, x, row.rect.y + 40.0 * s, if row.failed { p.insecure } else { p.text_muted });
            if let Some(done) = row.progress {
                let track = Rect::new(x, row.rect.y + 48.0 * s, room, 3.0 * s);
                sheet.fill_rounded_rect(track, track.h / 2.0, p.hover_bg);
                let w = (track.w * done).max(track.h);
                sheet.fill_rounded_rect(Rect::new(track.x, track.y, w, track.h), track.h / 2.0, p.accent);
            }
        }
        for (i, (item, hit)) in menu.items.iter().zip(&self.hits).enumerate() {
            let hover = menu.hover == Some(i);
            match &item.action {
                // The row itself.
                Action::Download(Verb::Open, _) => {}
                Action::Download(verb, _) => {
                    if hover {
                        sheet.fill_rounded_rect(*hit, 8.0 * s, p.hover_bg);
                    }
                    draw_icon(sheet, verb.icon(), *hit, 16.0 * s, if hover { p.text } else { p.text_muted });
                }
                _ => {
                    sheet.fill_rect(Rect::new(r.x, hit.y - 4.0 * s, r.w, 1.0), p.separator);
                    if hover {
                        sheet.fill_rounded_rect(*hit, 8.0 * s, p.hover_bg);
                    }
                    sheet.draw_text(fonts, font, size, &item.label, hit.x + 8.0 * s, baseline_in(fonts, font, size, *hit), p.accent);
                }
            }
        }
    }
}

fn kind_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && (1..=4).contains(&ext.chars().count()) && ext.chars().all(char::is_alphanumeric) => ext.to_uppercase(),
        _ => String::new(),
    }
}

fn detail_of(r: &DownloadRow) -> String {
    if r.finished {
        return format!("{} · Done", human_size(r.done));
    }
    if r.failed {
        return r.state.clone();
    }
    let size = match r.total {
        Some(t) if t > 0 => format!("{} of {}", human_size(r.done), human_size(t)),
        _ => human_size(r.done),
    };
    if r.paused {
        return format!("{size} · Paused");
    }
    let Some(speed) = r.speed.filter(|s| *s > 0) else { return size };
    let left = r.total.map(|t| t.saturating_sub(r.done) / speed).map(|secs| match secs {
        0..=59 => format!(" · {secs} s left"),
        60..=3599 => format!(" · {} min left", secs / 60),
        _ => format!(" · {} h left", secs / 3600),
    });
    format!("{size} · {}/s{}", human_size(speed), left.unwrap_or_default())
}

/// The buttons at the right of a row, from the right edge inwards.
fn buttons_of(r: &DownloadRow) -> [Option<Verb>; 2] {
    if r.finished {
        [Some(Verb::Remove), Some(Verb::Show)]
    } else if r.paused {
        [Some(Verb::Cancel), Some(Verb::Resume)]
    } else if r.active {
        [Some(Verb::Cancel), r.resumable.then_some(Verb::Pause)]
    } else if r.failed {
        [Some(Verb::Remove), Some(Verb::Retry)]
    } else {
        // Being saved: nothing to do but wait.
        [None, None]
    }
}

/// Lay out the panel with its right edge at `right`, below `top`; `rows`
/// has the oldest download first.
pub fn build(rows: &[DownloadRow], right: f32, top: f32, win: (f32, f32), s: f32) -> Menu {
    let w = (WIDTH * s).min(win.0 - 8.0 * s).max(BUTTON * 4.0 * s);
    let x = (right - w).min(win.0 - w - 4.0 * s).max(4.0 * s);
    let room = ((win.1 - top - (HEAD + FOOT + PAD) * s) / (ROW * s)).floor().max(1.0) as usize;
    let shown: Vec<&DownloadRow> = rows.iter().rev().take(ROWS.min(room)).collect();
    let mut items = Vec::new();
    let mut hits = Vec::new();
    let mut add = |label: &str, action: Action, rect: Rect| {
        items.push(MenuItem::new(label, action));
        hits.push(rect);
    };
    let b = BUTTON * s;
    add("", Action::Download(Verb::OpenFolder, None), Rect::new(x + w - PAD * s - b, top + 8.0 * s, b, b));
    let mut y = top + HEAD * s;
    let mut out = Vec::new();
    for r in &shown {
        let rect = Rect::new(x + PAD * s, y, w - 2.0 * PAD * s, ROW * s);
        let mut bx = rect.right() - 6.0 * s;
        for verb in buttons_of(r).into_iter().flatten() {
            bx -= b;
            add("", Action::Download(verb, Some(r.id)), Rect::new(bx, y + (rect.h - b) / 2.0, b, b));
        }
        if r.finished {
            add(&r.filename, Action::Download(Verb::Open, Some(r.id)), rect);
        }
        let progress = (r.active || r.paused).then(|| r.total.filter(|t| *t > 0).map_or(0.0, |t| (r.done as f32 / t as f32).clamp(0.0, 1.0)));
        out.push(Row { rect, id: r.id, name: r.filename.clone(), kind: kind_of(&r.filename), detail: detail_of(r), failed: r.failed, progress });
        y += rect.h;
    }
    if shown.is_empty() {
        y += ROW * s;
    }
    add("Show all downloads", Action::Downloads, Rect::new(x + PAD * s, y + 8.0 * s, w - 2.0 * PAD * s, 28.0 * s));
    y += FOOT * s;
    Menu::panel(Rect::new(x, top, w, y - top), items, Panel { rows: out, hits }, s)
}

impl App {
    /// Open the downloads panel, or lay it out again with the downloads as
    /// they are now.
    pub(crate) fn open_downloads_panel(&mut self) {
        let chrome = self.chrome();
        let r = chrome.button_rect(ToolButton::Downloads);
        let win = self.window_size();
        let rows = self.downloads.rows();
        let mut menu = build(&rows, r.right(), r.bottom() + 4.0 * chrome.s, (win.width as f32, win.height as f32), chrome.s);
        // The pointer may be on another row now: a download was added or removed.
        menu.hover = menu.item_at(self.cursor.x as f32, self.cursor.y as f32);
        self.menu = Some(menu);
        self.request_redraw();
    }

    /// Progress, a new download or a finished one while the panel is open.
    pub(crate) fn refresh_downloads_panel(&mut self) {
        if self.menu.as_ref().is_some_and(Menu::is_panel) {
            self.open_downloads_panel();
        }
    }

    pub(crate) fn downloads_panel_action(&mut self, verb: Verb, id: Option<u64>) {
        self.download_action(verb.name(), id);
        if verb.keeps_open() {
            self.open_downloads_panel();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: u64) -> DownloadRow {
        DownloadRow {
            id, url: "https://example.test/f".into(), filename: format!("file{id}.zip"), path: String::new(), done: 50, total: Some(100),
            state: "Downloading".into(), active: true, paused: false, resumable: true, finished: false, failed: false, speed: Some(10),
        }
    }

    fn action_at(m: &Menu, r: Rect) -> Action {
        m.items[m.item_at(r.x + r.w / 2.0, r.y + r.h / 2.0).expect("something there")].action.clone()
    }

    #[test]
    fn the_newest_is_on_top_and_the_panel_stays_in_the_window() {
        let rows: Vec<_> = (0..20).map(row).collect();
        for (w, h) in [(1200.0, 800.0), (320.0, 300.0)] {
            let m = build(&rows, w - 40.0, 90.0, (w, h), 1.0);
            assert!(m.rect.x >= 0.0 && m.rect.right() <= w && m.rect.bottom() <= h, "{:?} in {w}x{h}", m.rect);
            let first = m.items.iter().find_map(|i| match i.action { Action::Download(_, Some(id)) => Some(id), _ => None });
            assert_eq!(first, Some(19));
        }
    }

    #[test]
    fn a_button_wins_over_the_row_it_is_on() {
        let done = DownloadRow { active: false, finished: true, speed: None, ..row(7) };
        let m = build(&[done], 1000.0, 90.0, (1200.0, 800.0), 1.0);
        let rect = Rect::new(m.rect.x + PAD, m.rect.y + HEAD, m.rect.w - 2.0 * PAD, ROW);
        assert_eq!(action_at(&m, Rect::new(rect.x, rect.y, 100.0, rect.h)), Action::Download(Verb::Open, Some(7)));
        assert_eq!(action_at(&m, Rect::new(rect.right() - 6.0 - BUTTON, rect.y, BUTTON, rect.h)), Action::Download(Verb::Remove, Some(7)));
        assert_eq!(action_at(&m, Rect::new(rect.right() - 6.0 - 2.0 * BUTTON, rect.y, BUTTON, rect.h)), Action::Download(Verb::Show, Some(7)));
    }

    #[test]
    fn a_running_download_can_be_paused_only_when_it_can_resume() {
        assert_eq!(buttons_of(&row(1)), [Some(Verb::Cancel), Some(Verb::Pause)]);
        assert_eq!(buttons_of(&DownloadRow { resumable: false, ..row(1) }), [Some(Verb::Cancel), None]);
        assert_eq!(detail_of(&row(1)), "50 B of 100 B · 10 B/s · 5 s left");
    }

    #[test]
    fn a_click_on_the_button_opens_the_panel_and_not_a_page() {
        let mut app = crate::gui::snapshots::headless_app("downloads-panel");
        assert!(app.menu.is_none());
        app.open_downloads_panel();
        assert!(app.menu.as_ref().is_some_and(Menu::is_panel));
        // Laid out again only while it is open.
        app.refresh_downloads_panel();
        assert!(app.menu.is_some());
        app.menu = None;
        app.refresh_downloads_panel();
        assert!(app.menu.is_none());
    }
}
