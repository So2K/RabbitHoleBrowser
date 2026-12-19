//! Inline `<svg>` sizing regressions.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

/// An inline `<svg viewBox>` without width/height fills its container
/// (google.com's 24px app-launcher icon inside a 40px button rendered at
/// its 2x raster size, ~600px).
#[test]
fn svg_with_only_viewbox_fills_container() {
    let html = r#"<html><body style="margin:0">
        <a id="btn" href="/apps" style="display:inline-block;width:40px;height:40px;padding:8px;box-sizing:border-box">
          <svg id="icon" viewBox="0 0 24 24"><path d="M6,8c1.1,0 2,-0.9 2,-2s-0.9,-2 -2,-2 -2,0.9 -2,2 0.9,2 2,2z"/></svg></a>
        <div style="width:100px"><svg id="wide" viewBox="0 0 20 10"><rect width="20" height="10"/></svg></div>
        <svg id="sized" width="16" height="16" viewBox="0 0 24 24"><rect width="24" height="24"/></svg>
        </body></html>"#;
    let mut engine = Engine::new_bundled_fonts_only();
    let page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    let rect = |id: &str| page.rect_of(page.doc.element_by_id(id).unwrap()).unwrap();
    let icon = rect("icon");
    assert!((icon.w - 24.0).abs() < 0.5 && (icon.h - 24.0).abs() < 0.5, "{icon:?}");
    let wide = rect("wide");
    assert!((wide.w - 100.0).abs() < 0.5 && (wide.h - 50.0).abs() < 0.5, "{wide:?}");
    let sized = rect("sized");
    assert!((sized.w - 16.0).abs() < 0.5 && (sized.h - 16.0).abs() < 0.5, "{sized:?}");
}

/// `width` / `height` attributes of an inline `<svg>` with a unit are CSS
/// lengths: `1em` follows the element's font size (it rendered at twice
/// the size, its small-image raster scale).
#[test]
fn svg_size_attributes_accept_font_relative_units() {
    let html = r#"<html><body style="margin:0;font-size:14px">
        <svg id="em" width="1em" height="1em" viewBox="0 0 24 24" style="font-size:20px"><rect width="24" height="24"/></svg>
        <svg id="rem" width="2rem" height="1.5rem" viewBox="0 0 24 24"><rect width="24" height="24"/></svg>
        <svg id="width_only" width="3em" viewBox="0 0 24 12" style="font-size:10px"><rect width="24" height="12"/></svg>
        </body></html>"#;
    let mut engine = Engine::new_bundled_fonts_only();
    let page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    let rect = |id: &str| page.rect_of(page.doc.element_by_id(id).unwrap()).unwrap();
    let em = rect("em");
    assert!((em.w - 20.0).abs() < 0.5 && (em.h - 20.0).abs() < 0.5, "{em:?}");
    let rem = rect("rem");
    assert!((rem.w - 32.0).abs() < 0.5 && (rem.h - 24.0).abs() < 0.5, "{rem:?}");
    let wo = rect("width_only");
    assert!((wo.w - 30.0).abs() < 0.5 && (wo.h - 15.0).abs() < 0.5, "{wo:?}");
}
