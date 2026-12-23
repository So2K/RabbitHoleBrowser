//! The line icons of the browser interface: paths in a 24 x 24 box, stroked
//! at the size and colour they are needed in.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::sheet::Sheet;
use rabbithole_engine::gfx::{parse_svg_path, Canvas, Color, FillRule, LineCap, LineJoin, Paint, PathSeg, Rect, StrokeStyle};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Home,
    Star,
    StarFilled,
    Download,
    Menu,
    Plus,
    Search,
    Lock,
    Info,
    Warning,
    Clock,
    Globe,
    ChevronsRight,
    Up,
    Down,
    Minimize,
    Maximize,
    Restore,
    Pause,
    Play,
    Folder,
}

const STAR: &str = "M12 3.6l2.6 5.3 5.8.8-4.2 4.1 1 5.8L12 16.9l-5.2 2.7 1-5.8-4.2-4.1 5.8-.8z";
const CIRCLE: &str = "M12 3.5C16.7 3.5 20.5 7.3 20.5 12C20.5 16.7 16.7 20.5 12 20.5C7.3 20.5 3.5 16.7 3.5 12C3.5 7.3 7.3 3.5 12 3.5z";

impl Icon {
    fn path(self) -> String {
        match self {
            Icon::Back => "M19.5 12H5M11.5 5.5L5 12l6.5 6.5".into(),
            Icon::Forward => "M4.5 12H19M12.5 5.5L19 12l-6.5 6.5".into(),
            Icon::Reload => "M19 12C19 15.9 15.9 19 12 19C8.1 19 5 15.9 5 12C5 8.1 8.1 5 12 5C14.4 5 16.5 6.1 17.8 8L19 9.4M19.3 4.6V9.5H14.4".into(),
            Icon::Close => "M6.5 6.5l11 11M17.5 6.5l-11 11".into(),
            Icon::Home => "M4 11.2L12 4.5l8 6.7M6 9.8V19.5H10V14H14V19.5H18V9.8".into(),
            Icon::Star | Icon::StarFilled => STAR.into(),
            Icon::Download => "M12 4V15M7 10.5L12 15.5l5-5M5 19.5H19".into(),
            Icon::Menu => String::new(),
            Icon::Plus => "M12 5V19M5 12H19".into(),
            Icon::Search => "M15.6 15.6L20.5 20.5M17.5 11C17.5 14.6 14.6 17.5 11 17.5C7.4 17.5 4.5 14.6 4.5 11C4.5 7.4 7.4 4.5 11 4.5C14.6 4.5 17.5 7.4 17.5 11z".into(),
            Icon::Lock => "M6.5 10.5H17.5V19.5H6.5zM8.5 10.5V8C8.5 6 10 4.5 12 4.5C14 4.5 15.5 6 15.5 8V10.5".into(),
            Icon::Info => format!("{CIRCLE}M12 11V16.2M12 7.6V8"),
            Icon::Warning => "M12 4.5L21 19.5H3zM12 10V14.2M12 16.6V17".into(),
            Icon::Clock => format!("{CIRCLE}M12 7.5V12L15.2 14"),
            Icon::Globe => format!("{CIRCLE}M3.8 12H20.2M12 3.6C14.6 6 15.8 8.8 15.8 12C15.8 15.2 14.6 18 12 20.4C9.4 18 8.2 15.2 8.2 12C8.2 8.8 9.4 6 12 3.6z"),
            Icon::ChevronsRight => "M6 6.5l5.5 5.5L6 17.5M13 6.5l5.5 5.5L13 17.5".into(),
            Icon::Up => "M5.5 15l6.5-6.5 6.5 6.5".into(),
            Icon::Down => "M5.5 9l6.5 6.5L18.5 9".into(),
            Icon::Minimize => "M5 12H19".into(),
            Icon::Maximize => "M5.5 5.5H18.5V18.5H5.5z".into(),
            Icon::Pause => "M8.5 5.5V18.5M15.5 5.5V18.5".into(),
            Icon::Play => "M8 5.5L18.5 12L8 18.5z".into(),
            Icon::Folder => "M4 6.5H10L12 9H20V18.5H4z".into(),
            Icon::Restore => "M5 8.5H15.5V19H5zM8.5 8.5V5H19V15.5H15.5".into(),
        }
    }

    fn segments(self) -> &'static [PathSeg] {
        static PATHS: OnceLock<std::sync::Mutex<HashMap<Icon, &'static [PathSeg]>>> = OnceLock::new();
        let mut paths = PATHS.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
        // One short path per icon lives as long as the program.
        paths.entry(self).or_insert_with(|| Vec::leak(parse_svg_path(&self.path())))
    }
}

/// Draw `icon` centred in `rect`, `size` device px across.
pub fn draw_icon(sheet: &mut Sheet, icon: Icon, rect: Rect, size: f32, color: Color) {
    // Whole pixels keep straight strokes sharp.
    let x = (rect.x + (rect.w - size) / 2.0).round();
    let y = (rect.y + (rect.h - size) / 2.0).round();
    sheet.icon(icon, x, y, size, color);
}

/// The icon itself, its box at `(x, y)`.
pub fn paint(canvas: &mut Canvas, icon: Icon, x: f32, y: f32, size: f32, color: Color) {
    let k = size / 24.0;
    if icon == Icon::Menu {
        let d = (3.6 * k).max(2.0);
        for cy in [5.5, 12.0, 18.5] {
            canvas.fill_rounded_rect(Rect::new(x + 12.0 * k - d / 2.0, y + cy * k - d / 2.0, d, d), d / 2.0, color);
        }
        return;
    }
    let paint = Paint::Solid(color);
    canvas.push_transform([k, 0.0, 0.0, k, x, y]);
    if icon == Icon::StarFilled {
        canvas.fill_path(icon.segments(), FillRule::NonZero, &paint);
    }
    // The window buttons are hairlines, like the system's own.
    let width = if matches!(icon, Icon::Minimize | Icon::Maximize | Icon::Restore) { 1.0 / k } else { (1.35 / k).clamp(1.7, 2.2) };
    let style = StrokeStyle { width, cap: LineCap::Round, join: LineJoin::Round, ..StrokeStyle::default() };
    canvas.stroke_path(icon.segments(), &style, &paint);
    canvas.pop_transform();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_paints_inside_its_box() {
        use Icon::*;
        for icon in [Back, Forward, Reload, Close, Home, Star, StarFilled, Download, Menu, Plus, Search, Lock, Info, Warning, Clock, Globe, ChevronsRight, Up, Down, Minimize, Maximize, Restore] {
            let mut c = Canvas::new(40, 40);
            c.fill_rect(Rect::new(0.0, 0.0, 40.0, 40.0), Color::WHITE);
            paint(&mut c, icon, 8.0, 8.0, 24.0, Color::BLACK);
            let dark: Vec<usize> = (0..1600).filter(|i| Color::from_u32(c.data[*i]).r < 128).collect();
            assert!(dark.len() > 8, "{icon:?} paints nothing");
            assert!(dark.iter().all(|i| (7..33).contains(&(i % 40)) && (7..33).contains(&(i / 40))), "{icon:?} leaves its box");
        }
    }
}
