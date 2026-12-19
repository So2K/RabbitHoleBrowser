//! Style rules see the display's device pixel ratio, and a change of it
//! restyles the page (also its frames).

use rabbithole_engine::dom::{Document, NodeId};
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

const VP: Viewport = Viewport { width: 800.0, height: 600.0 };

fn by_id(page: &Page, id: &str) -> NodeId {
    page.doc.descendants(Document::ROOT).find(|&n| page.doc.attr(n, "id") == Some(id)).unwrap()
}

fn width_of(page: &Page, id: &str) -> f32 {
    page.rect_of(by_id(page, id)).map(|r| r.w).unwrap()
}

const HTML: &str = r#"<!doctype html><style>
  body { margin: 0 }
  #a { width: 100px; height: 10px }
  @media (min-resolution: 2dppx) { #a { width: 200px } }
  @media (-webkit-min-device-pixel-ratio: 3) { #a { width: 300px } }
</style><div id=a></div>"#;

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        rabbithole_css::media::set_device_pixel_ratio(1.0);
    }
}

#[test]
fn media_rules_follow_the_device_pixel_ratio() {
    let _restore = Restore;
    let mut engine = Engine::new_bundled_fonts_only();
    engine.set_device_pixel_ratio(2.625);
    let mut page = engine.load_html(HTML, Url::parse("https://example.test/").unwrap(), VP);
    engine.restyle(&mut page);
    assert_eq!(width_of(&page, "a"), 200.0);
    engine.set_device_pixel_ratio(3.0);
    engine.restyle(&mut page);
    assert_eq!(width_of(&page, "a"), 300.0);
    engine.set_device_pixel_ratio(1.0);
    engine.restyle(&mut page);
    assert_eq!(width_of(&page, "a"), 100.0);
    engine.set_device_pixel_ratio(2.0);
    engine.restyle(&mut page);
    assert_eq!(width_of(&page, "a"), 200.0);
}

#[test]
fn frames_share_the_device_pixel_ratio() {
    let _restore = Restore;
    let mut engine = Engine::new_bundled_fonts_only();
    engine.set_device_pixel_ratio(2.0);
    let inner = HTML.replace('"', "&quot;");
    let html = format!("<!doctype html><body style=\"margin:0\"><iframe id=f width=400 height=100 srcdoc=\"{inner}\"></iframe>");
    let mut page = engine.load_html(&html, Url::parse("https://example.test/").unwrap(), VP);
    engine.restyle(&mut page);
    for _ in 0..5 {
        engine.tick(&mut page);
    }
    let frame_width = |page: &Page| {
        let mut width = None;
        page.for_each_frame_page(&mut |p| {
            let node = p.doc.descendants(Document::ROOT).find(|&n| p.doc.attr(n, "id") == Some("a"));
            if let Some(w) = node.and_then(|n| p.rect_of(n)).map(|r| r.w) {
                width = Some(w);
            }
        });
        width
    };
    // The srcdoc frame loads on later ticks; under GC stress that can take a while.
    let settle = |engine: &Engine, page: &mut Page, want: f32| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while frame_width(page) != Some(want) && std::time::Instant::now() < deadline {
            engine.tick(page);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        frame_width(page)
    };
    assert_eq!(settle(&engine, &mut page, 200.0), Some(200.0));
    engine.set_device_pixel_ratio(1.0);
    engine.restyle(&mut page);
    assert_eq!(settle(&engine, &mut page, 100.0), Some(100.0));
}
