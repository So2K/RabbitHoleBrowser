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

#[test]
fn svg_text_applies_zoom_only_when_mapping_user_units_to_the_viewport() {
    let drawing = |viewport: &str, text: &str| render(&format!(r#"
        <!doctype html><body style="margin:0">
        <svg style="display:block;{viewport}">
          <text x="5" y="35" style="{text}">X<tspan style="font-size:75%">XX</tspan></text>
        </svg>"#));
    // Both expose a 100 by 50 user space in a 200 by 100 CSS box.
    let reference = render(r#"<!doctype html><body style="margin:0">
        <svg width="200" height="100" viewBox="0 0 100 50" style="display:block;font-size:20px">
          <text x="5" y="35">X<tspan style="font-size:75%">XX</tspan></text>
        </svg>"#);
    assert!(reference.data.iter().filter(|&&c| c & 0xffffff == 0).count() > 25);
    for text in ["", "zoom:3", "zoom:0.5;font-size:20px"] {
        let zoomed = drawing("width:100px;height:50px;zoom:2;font-size:20px", text);
        let diff = reference.data.iter().zip(&zoomed.data).filter(|(a, b)| a != b).count();
        assert_eq!(diff, 0, "inner style {text}");
    }
}

#[test]
fn svg_absolute_line_height_has_the_same_user_units_as_font_size() {
    let drawing = |line_height: &str| render(&format!(r#"
        <!doctype html><body style="margin:0">
        <svg style="display:block;width:100px;height:50px;zoom:2">
          <text x="5" y="16" style="white-space:pre-line;font-size:16px;line-height:{line_height}">X
             Y</text>
        </svg>"#));
    let units = drawing("1.5");
    let pixels = drawing("24px");
    assert!(units.data[60 * 200..].iter().any(|&c| c & 0xffffff == 0));
    assert!(pixels.data == units.data);
}
