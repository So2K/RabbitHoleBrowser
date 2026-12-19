//! An inline `<svg>` without a viewBox takes the size CSS gives its box as
//! its viewport: user units are CSS px, not scaled from a 300x150 default.
use rabbithole_engine::{gfx::Canvas, net::Url, Engine, Viewport};

fn render(source: &str) -> Canvas {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    let mut page = engine.load_html(source, Url::parse("https://example.test/").unwrap(), Viewport { width: 200., height: 100. });
    engine.present(&mut page);
    let mut canvas = Canvas::new(200, 100);
    engine.render(&page, &mut canvas, 0., 0.);
    canvas
}

fn rgb(canvas: &Canvas, x: u32, y: u32) -> u32 {
    canvas.data[(y * canvas.width + x) as usize] & 0xffffff
}

#[test]
fn svg_sized_by_percentages_keeps_user_units_in_css_px() {
    let page = r##"<!doctype html><body style="margin:0"><div style="position:relative;width:100px;height:40px">
        <svg style="position:absolute;inset:0;width:100%;height:100%"><rect x="80" y="10" width="20" height="20" fill="#00ff00"/></svg></div>"##;
    let canvas = render(page);
    // (Scaled from the 300x150 default, the rect would sit near x=27..33.)
    assert_eq!(rgb(&canvas, 90, 20), 0x00ff00);
    assert_ne!(rgb(&canvas, 30, 12), 0x00ff00);
}
