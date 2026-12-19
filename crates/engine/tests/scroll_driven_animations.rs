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

const NAMED: &str = "<!doctype html><style>\
    @keyframes grow{from{width:0}to{width:100px}}\
    body{margin:0;timeline-scope:--s}\
    #scroller{overflow:auto;height:200px;width:300px;scroll-timeline:--s block}\
    #inner{height:1000px}\
    .bar{height:10px;background:#00f;width:0;animation:grow 1s linear both;animation-timeline:--s}</style>\
    <div id=outside class=bar></div><div id=scroller><div id=inner><div id=inside class=bar></div></div></div>";

#[test]
fn named_timelines_follow_their_scroller_and_timeline_scope_reaches_siblings() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, NAMED);
    settle(&mut engine, &mut page);
    let scroller = page.doc.element_by_id("scroller").unwrap();
    // Scroll range: 1000 - 200 = 800.
    assert!(engine.set_element_scroll(&mut page, scroller, 0.0, 200.0));
    settle(&mut engine, &mut page);
    assert!((width_of(&page, "inside") - 25.0).abs() < 0.5, "descendant: {}", width_of(&page, "inside"));
    assert!((width_of(&page, "outside") - 25.0).abs() < 0.5, "through timeline-scope: {}", width_of(&page, "outside"));
}

#[test]
fn animation_range_limits_the_progress() {
    let mut engine = Engine::new_bundled_fonts_only();
    let html = PROGRESS.replace("animation-timeline:scroll()", "animation-timeline:scroll();animation-range:25% 75%");
    let mut page = load(&mut engine, &html);
    settle(&mut engine, &mut page);
    // Range 350..1050 of the 1400px scroll range.
    engine.set_page_scroll(&mut page, 0.0, 350.0);
    settle(&mut engine, &mut page);
    assert!(width_of(&page, "bar") < 0.5, "{}", width_of(&page, "bar"));
    engine.set_page_scroll(&mut page, 0.0, 700.0);
    settle(&mut engine, &mut page);
    assert!((width_of(&page, "bar") - 50.0).abs() < 0.5, "{}", width_of(&page, "bar"));
    engine.set_page_scroll(&mut page, 0.0, 1300.0);
    settle(&mut engine, &mut page);
    assert!((width_of(&page, "bar") - 100.0).abs() < 0.5, "{}", width_of(&page, "bar"));
}

#[test]
fn animation_events_fire_as_the_progress_crosses_the_range() {
    let mut engine = Engine::new_bundled_fonts_only();
    let html = format!("{PROGRESS}<script>window.log=[];for(const t of ['animationstart','animationend'])document.getElementById('bar').addEventListener(t,e=>log.push(e.type));</script>");
    let mut page = load(&mut engine, &html);
    settle(&mut engine, &mut page);
    engine.set_page_scroll(&mut page, 0.0, 500.0);
    settle(&mut engine, &mut page);
    engine.set_page_scroll(&mut page, 0.0, 1400.0);
    settle(&mut engine, &mut page);
    let log = engine.eval_in_page(&mut page, "log.join()");
    assert!(log.contains("animationstart,animationend"), "{log}");
}

/// What the incremental paints show after a scroll is what a fresh paint
/// shows, with tiled rendering on and off.
fn pixels_follow_the_scroll(tiles: bool) {
    rabbithole_engine::tiles::set_test_override(Some(tiles));
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, PROGRESS);
    settle(&mut engine, &mut page);
    let mut canvas = rabbithole_engine::gfx::Canvas::new(800, 600);
    let _ = engine.render_damage(&mut page, &mut canvas);
    let blue = |c: &rabbithole_engine::gfx::Canvas, x: usize| c.data[5 * 800 + x] & 0xFFFFFF == 0x0000FF;
    assert!(!blue(&canvas, 25), "no progress yet");
    engine.set_page_scroll(&mut page, 0.0, 700.0);
    settle(&mut engine, &mut page);
    let _ = engine.render_damage(&mut page, &mut canvas);
    assert!(blue(&canvas, 25) && !blue(&canvas, 75), "the bar is 50px wide at half way (tiles {tiles})");
    let mut fresh = rabbithole_engine::gfx::Canvas::new(800, 600);
    engine.render(&page, &mut fresh, 0.0, 700.0);
    assert!(blue(&fresh, 25) && !blue(&fresh, 75));
    rabbithole_engine::tiles::set_test_override(None);
}

/// (One test: the tiles switch is global to the process.)
#[test]
fn pixels_follow_the_scroll_with_and_without_tiles() {
    pixels_follow_the_scroll(true);
    pixels_follow_the_scroll(false);
}

const RANGE_UPDATE: &str = "<!doctype html><style>\
    @keyframes anim{from{transform:translateX(100px)}to{transform:translateX(0px)}}\
    #scroller{border:1px solid black;overflow:hidden;width:300px;height:200px}\
    #target{margin:800px 10px 0;width:100px;height:100px;background:green;animation:anim auto linear;animation-timeline:--timeline;view-timeline:--timeline}\
    #target.exit-range{animation-range-start:exit 0%;animation-range-end:exit 100%}\
    </style><div id=scroller><div id=target></div><div style=height:800px></div></div>";

fn transform_of(page: &Page, id: &str) -> String {
    format!("{:?}", page.styles.get(page.doc.element_by_id(id).unwrap()).unwrap().transform)
}

#[test]
fn a_range_change_while_scrolled_is_picked_up() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = load(&mut engine, RANGE_UPDATE);
    settle(&mut engine, &mut page);
    let scroller = page.doc.element_by_id("scroller").unwrap();
    // Cover range 800-200+..: exit 60% at 860 once the exit range applies.
    engine.set_element_scroll(&mut page, scroller, 0.0, 860.0);
    settle(&mut engine, &mut page);
    let cover = transform_of(&page, "target");
    engine.eval_in_page(&mut page, "document.getElementById('target').classList.add('exit-range')");
    settle(&mut engine, &mut page);
    let exit = transform_of(&page, "target");
    assert_ne!(cover, exit, "the new range changes the progress: {cover} vs {exit}");
    assert!(exit.contains("39.99") || exit.contains("40"), "{exit}");
}

const MARGINS: &str = "<!doctype html><style>body{margin:0}\
    #scroller{overflow:hidden;width:300px;height:200px}\
    #target{margin:800px 10px;width:100px;height:100px}</style>\
    <div id=scroller><div id=target></div></div>";

#[test]
fn a_scroller_reaches_the_block_end_margin_of_its_last_child() {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    let mut page = load(&mut engine, MARGINS);
    // 800 + 100 + 800 of content.
    assert_eq!(engine.eval_in_page(&mut page, "document.getElementById('scroller').scrollHeight"), "1700");
}
