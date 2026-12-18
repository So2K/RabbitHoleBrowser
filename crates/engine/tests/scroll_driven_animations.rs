//! Animations driven by scroll progress: `animation-timeline: scroll()` and
//! `view()` follow the scroll position instead of the clock, re-sample when
//! something scrolls, and leave the page idle when nothing does.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

const PROGRESS: &str = "<!doctype html><style>\
    @keyframes grow{from{width:0}to{width:100px}}\
    body{margin:0}\
    #bar{position:fixed;top:0;left:0;height:10px;background:#00f;width:0;animation:grow 1s linear both;animation-timeline:scroll()}\
    #tall{height:2000px}</style><div id=bar></div><div id=tall></div>";

const REVEAL: &str = "<!doctype html><style>\
    @keyframes fade{from{opacity:0}to{opacity:1}}\
    body{margin:0}\
    #spacer{height:1000px}\
    #box{height:100px;background:#0a0;animation:fade 1s linear both;animation-timeline:view()}\
    #after{height:2000px}</style><div id=spacer></div><div id=box></div><div id=after></div>";

fn load(engine: &mut Engine, html: &str) -> Page {
    engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 })
}

fn width_of(page: &Page, id: &str) -> f32 {
    page.layout_rect_of(page.doc.element_by_id(id).unwrap()).unwrap().w
}

fn opacity_of(page: &Page, id: &str) -> f32 {
    page.styles.get(page.doc.element_by_id(id).unwrap()).unwrap().opacity
}

fn settle(engine: &mut Engine, page: &mut Page) {
    for _ in 0..4 {
        let _ = engine.tick(page);
    }
    engine.flush_layout(page);
}

#[test]
fn scroll_timeline_follows_the_page_scroll() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, PROGRESS);
    settle(&mut engine, &mut page);
    assert_eq!(width_of(&page, "bar"), 0.0);
    // Scroll range: 2000 - 600 = 1400.
    engine.set_page_scroll(&mut page, 0.0, 700.0);
    settle(&mut engine, &mut page);
    assert!((width_of(&page, "bar") - 50.0).abs() < 0.5, "half way: {}", width_of(&page, "bar"));
    engine.set_page_scroll(&mut page, 0.0, 1400.0);
    settle(&mut engine, &mut page);
    assert!((width_of(&page, "bar") - 100.0).abs() < 0.5, "at the end: {}", width_of(&page, "bar"));
    engine.set_page_scroll(&mut page, 0.0, 0.0);
    settle(&mut engine, &mut page);
    assert_eq!(width_of(&page, "bar"), 0.0);
}

#[test]
fn view_timeline_reveals_as_the_subject_crosses_the_viewport() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, REVEAL);
    settle(&mut engine, &mut page);
    // Cover range: the box (1000..1100) spans scroll 400..1100.
    assert_eq!(opacity_of(&page, "box"), 0.0);
    engine.set_page_scroll(&mut page, 0.0, 750.0);
    settle(&mut engine, &mut page);
    assert!((opacity_of(&page, "box") - 0.5).abs() < 0.01, "{}", opacity_of(&page, "box"));
    engine.set_page_scroll(&mut page, 0.0, 1100.0);
    settle(&mut engine, &mut page);
    assert_eq!(opacity_of(&page, "box"), 1.0, "filled forwards after the range");
}

#[test]
fn an_idle_scroll_driven_animation_asks_for_no_frames() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, PROGRESS);
    engine.set_page_scroll(&mut page, 0.0, 300.0);
    settle(&mut engine, &mut page);
    assert!(page.anim.next_due().is_none(), "nothing scrolls: no frame is due");
    for _ in 0..5 {
        assert!(!engine.tick(&mut page).relayout, "an idle tick changes nothing");
    }
    assert!(page.anim.next_due().is_none());
    // A scroll makes one frame due; after it, none again.
    engine.set_page_scroll(&mut page, 0.0, 400.0);
    settle(&mut engine, &mut page);
    assert!(page.anim.next_due().is_none());
}

#[test]
fn a_nonscrollable_page_has_inactive_timelines() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, "<!doctype html><style>@keyframes grow{from{width:0}to{width:100px}}#bar{height:10px;width:7px;animation:grow 1s linear both;animation-timeline:scroll()}</style><div id=bar></div>");
    settle(&mut engine, &mut page);
    assert_eq!(width_of(&page, "bar"), 7.0, "no scroller range: the animation has no effect");
}
