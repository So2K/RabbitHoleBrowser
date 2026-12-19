//! An animated transform that moves nothing layout reads repaints without laying the page out again.
use rabbithole_engine::gfx::Canvas;
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use std::time::Duration;

const SPINNER: &str = "<style>@keyframes spin{from{transform:rotate(0)}to{transform:rotate(360deg)}}\
#s{display:inline-block;width:24px;height:24px;border:4px solid #36c;border-top-color:transparent;border-radius:50%;animation:spin 1s linear infinite}\
#o{width:60px;height:60px;background:#c30;animation:grow 1s linear infinite alternate}\
@keyframes grow{from{width:60px}to{width:300px}}</style>";

fn page_html(extra: &str) -> String {
    let mut html = format!("<!doctype html><body style='margin:0;font:15px sans-serif'>{SPINNER}<header style='height:120px;padding:8px'><span id=s></span></header>{extra}");
    for i in 0..200 {
        html += &format!("<div style='padding:4px;border-bottom:1px solid #ccc'>Row {i} with some words to lay out</div>");
    }
    html
}

fn run(extra: &str, steps: usize) -> (rabbithole_engine::Page, Engine, Canvas) {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = engine.load_html(&page_html(extra), Url::parse("https://example.test/").unwrap(), Viewport { width: 600.0, height: 400.0 });
    let mut canvas = Canvas::new(600, 400);
    let _ = engine.render_damage(&mut page, &mut canvas);
    for _ in 0..steps {
        std::thread::sleep(Duration::from_millis(20));
        let _ = engine.tick(&mut page);
        let _ = engine.render_damage(&mut page, &mut canvas);
    }
    (page, engine, canvas)
}

#[test]
fn a_spinner_inside_its_ancestors_repaints_without_layout() {
    // `RH_NO_PAINT_PATCH=1` lays out for every step on purpose; there is nothing to count then.
    if std::env::var("RH_NO_PAINT_PATCH").is_ok_and(|v| v == "1") {
        return;
    }
    let (mut page, engine, canvas) = run("", 12);
    let st = page.incr.stats.clone();
    assert!(st.paint_only_patches >= 3, "patches: {}", st.paint_only_patches);
    assert!(st.layout_incremental <= 2, "layout passes while spinning: {}", st.layout_incremental);
    assert_matches_relayout(&engine, &mut page, &canvas);
}

fn assert_matches_relayout(engine: &Engine, page: &mut rabbithole_engine::Page, painted: &Canvas) {
    // The damage path expects an existing canvas. Rebuild the display
    // list at the same animation time, then paint every pixel from it.
    page.incr.invalidate_layout();
    engine.present(page);
    let mut fresh = Canvas::new(600, 400);
    engine.render(page, &mut fresh, 0.0, 0.0);
    let differences = painted.data.iter().zip(&fresh.data).filter(|(a, b)| a != b).count();
    assert_eq!(differences, 0, "pixels changed after a full layout");
}

#[test]
fn the_first_frame_matches_a_full_layout_before_the_animation_advances() {
    let (mut page, engine, canvas) = run("", 0);
    assert_matches_relayout(&engine, &mut page, &canvas);
}

#[test]
fn an_animation_that_changes_layout_still_lays_out() {
    let (page, _e, _c) = run("<div id=o></div>", 8);
    assert!(page.incr.stats.layout_incremental >= 4, "layout passes: {}", page.incr.stats.layout_incremental);
}
