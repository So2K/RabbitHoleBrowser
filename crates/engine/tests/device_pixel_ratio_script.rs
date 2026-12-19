//! What a page's script sees of the display: `devicePixelRatio`, `matchMedia` resolution, integral `innerWidth`
//! and the screen size (the viewport until the embedder gives the display).

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

const PAGE: &str = "<!doctype html><body><script>\
    function probe() { document.title = [devicePixelRatio, matchMedia('(min-resolution: 2dppx)').matches, innerWidth, innerHeight, \
    visualViewport.width !== innerWidth, screen.width, screen.height, matchMedia('(device-width: 412px)').matches].join(); }\
    probe();</script></body>";

fn load(dpr: f32, screen: Option<(f32, f32)>) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    engine.set_device_pixel_ratio(dpr);
    engine.set_screen_size(screen);
    let mut page = engine.load_html(PAGE, Url::parse("https://example.test/").unwrap(), Viewport { width: 411.428_55, height: 699.8 });
    for _ in 0..4 {
        engine.tick(&mut page);
    }
    (engine, page)
}

fn title(page: &Page) -> String {
    page.doc.title().unwrap_or_default()
}

#[test]
fn a_page_at_ratio_one_sees_the_viewport_as_the_screen() {
    let (_e, page) = load(1.0, None);
    assert_eq!(title(&page), "1,false,411,700,true,411,700,false");
}

#[test]
fn a_page_at_a_phone_ratio_sees_the_display() {
    let (_e, page) = load(2.625, Some((412.0, 892.0)));
    assert_eq!(title(&page), "2.625,true,411,700,true,412,892,true");
}
