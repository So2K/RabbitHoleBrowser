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
fn drawings_inherit_paint_from_html_ancestors() {
    let html = r##"<!doctype html><style>body{margin:0} svg{display:block;float:left} .q{fill:#840} .y{fill:currentColor;color:#ff0}</style><style id=s></style>
        <div style="fill:#0f0"><div><svg width=20 height=20><path d="M0 0h20v20H0z"/></svg></div></div>
        <div class=y><svg width=20 height=20><path d="M0 0h20v20H0z"/></svg></div>
        <div style="fill:#0f0"><svg width=20 height=20 fill="#00f"><path d="M0 0h20v20H0z"/></svg></div>
        <div id=d><b><svg width=20 height=20><path d="M0 0h20v20H0z"/></svg></b></div>
        <div id=e><svg width=20 height=20><path d="M0 0h20v20H0z"/></svg></div>
        <div style="fill:#f80"><svg width=20 height=20 fill=inherit><path d="M0 0h20v20H0z"/></svg></div>
        <div style="fill:#08f"><svg width=20 height=20 style="fill:inherit"><path d="M0 0h20v20H0z"/></svg></div>
        <svg class=q width=20 height=20><path class=q fill="#00f" d="M0 0h20v20H0z"/></svg>
        <script>window.go = () => { s.sheet.insertRule('#d{fill:#f0f}'); e.style.fill = '#0ff'; }; setTimeout(go, 0);</script>"##;
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 200., height: 100. });
    engine.present(&mut page);
    let shot = |page: &rabbithole_engine::Page, engine: &mut Engine| {
        let mut canvas = Canvas::new(200, 100);
        engine.render(page, &mut canvas, 0., 0.);
        [10, 30, 50, 70, 90, 110, 130, 150].map(|x| rgb(&canvas, x, 10))
    };
    assert_eq!(shot(&page, &mut engine)[..3], [0x00ff00, 0xffff00, 0x0000ff]);
    for _ in 0..20 {
        engine.tick(&mut page);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    engine.present(&mut page);
    assert_eq!(shot(&page, &mut engine), [0x00ff00, 0xffff00, 0x0000ff, 0xff00ff, 0x00ffff, 0xff8800, 0x0088ff, 0x884400]);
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

#[test]
fn a_viewbox_keeps_its_shape_in_a_box_of_another_shape() {
    // A 24 x 24 icon in a 40 x 80 box: 40 x 40 in the middle.
    let icon = |attributes: &str| render(&format!(r##"<!doctype html><body style="margin:0"><div style="width:40px;height:80px">
        <svg {attributes} viewBox="0 0 24 24" style="display:block;width:100%;height:100%"><rect width="24" height="24" fill="#00ff00"/></svg></div>"##));
    let canvas = icon("");
    assert_eq!(rgb(&canvas, 20, 40), 0x00ff00);
    assert_eq!(rgb(&canvas, 20, 10), 0xffffff);
    assert_eq!(rgb(&canvas, 20, 70), 0xffffff);
    assert_eq!(rgb(&icon("preserveAspectRatio=\"none\""), 20, 10), 0x00ff00);
}

#[test]
fn html_in_a_foreign_object_is_drawn_and_clipped_by_the_drawing() {
    let canvas = render(r##"<!doctype html><body style="margin:0"><svg width="100" height="100" viewBox="0 0 50 50">
        <clipPath id="c"><rect width="25" height="50"/></clipPath>
        <foreignObject width="50" height="50" clip-path="url(#c)"><div xmlns="http://www.w3.org/1999/xhtml" style="width:50px;height:20px;background:#0000ff"></div></foreignObject></svg>"##);
    assert_eq!(rgb(&canvas, 20, 20), 0x0000ff);
    assert_eq!(rgb(&canvas, 70, 20), 0xffffff, "clipped");
    assert_eq!(rgb(&canvas, 20, 60), 0xffffff, "nothing below the block");
}

#[test]
fn definitions_of_another_drawing_apply() {
    let canvas = render(r##"<!doctype html><body style="margin:0"><svg width="0" height="0" style="position:absolute"><defs>
        <linearGradient id="g"><stop stop-color="#ff0000"/><stop offset="1" stop-color="#ff0000"/></linearGradient>
        <clipPath id="c"><rect width="30" height="60"/></clipPath></defs></svg>
        <svg width="60" height="60" style="display:block"><rect width="60" height="60" fill="url(#g)" clip-path="url(#c)"/></svg>"##);
    assert_eq!(rgb(&canvas, 10, 30), 0xff0000);
    assert_eq!(rgb(&canvas, 50, 30), 0xffffff);
}
