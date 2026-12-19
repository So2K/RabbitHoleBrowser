//! Scroll snapping of scrolls made by script and the re-snap after layout.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(body: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    let page = engine.load_html(
        &format!("<!doctype html><style>html,body{{margin:0;padding:0}}</style>{body}"),
        Url::parse("https://example.test/snap").unwrap(),
        Viewport { width: 800., height: 600. },
    );
    (engine, page)
}

fn eval(engine: &Engine, page: &mut Page, script: &str) -> String {
    engine.eval_in_page(page, script).trim_matches(|c| c == '\'' || c == '"').to_string()
}

const SLIDES: &str = r#"
    <div id=port style="width:300px;height:100px;overflow:auto;display:flex;scroll-snap-type:x mandatory;scroll-padding:0 0 0 20px">
        <div style="flex:none;width:300px;scroll-snap-align:start;scroll-margin-left:20px"></div>
        <div style="flex:none;width:300px;scroll-snap-align:start;scroll-margin-left:20px"></div>
        <div style="flex:none;width:300px;scroll-snap-align:start;scroll-margin-left:20px"></div>
    </div>"#;

#[test]
fn script_scrolls_land_on_snap_positions() {
    let (engine, mut page) = load(SLIDES);
    // Padding and margin both pull the snap position back by 20: 0 (clamped), 260 and 560.
    let result = eval(&engine, &mut page, r#"
        const port = document.getElementById('port');
        const at = x => { port.scrollTo(x, 0); return port.scrollLeft; };
        [at(100), at(200), at(460), at(5000)].join(',')
    "#);
    assert_eq!(result, "0,260,560,600");
}

#[test]
fn without_a_snap_type_scrolls_stay_where_they_are() {
    let (engine, mut page) = load(&SLIDES.replace("scroll-snap-type:x mandatory;", ""));
    let result = eval(&engine, &mut page, "const p = document.getElementById('port'); p.scrollLeft = 123; String(p.scrollLeft)");
    assert_eq!(result, "123");
}

#[test]
fn the_viewport_snaps_too() {
    let (engine, mut page) = load(r#"
        <style>html{scroll-snap-type:y mandatory} section{height:600px;scroll-snap-align:start}</style>
        <section></section><section></section><section></section>"#);
    let result = eval(&engine, &mut page, "window.scrollTo(0, 800); String(window.scrollY)");
    assert_eq!(result, "600");
}

#[test]
fn a_mandatory_container_snaps_again_when_its_slides_move() {
    let (engine, mut page) = load(r#"
        <style>#port{width:300px;height:100px;overflow:auto;scroll-snap-type:y mandatory} .s{height:100px;scroll-snap-align:start}</style>
        <div id=port><div class=s></div><div class=s></div><div class=s></div></div>"#);
    let result = eval(&engine, &mut page, r#"
        const p = document.getElementById('port');
        p.scrollTop = 100;
        const before = p.scrollTop;
        for (const s of document.querySelectorAll('.s')) s.style.height = '80px';
        p.offsetHeight;
        String(before)
    "#);
    assert_eq!(result, "100");
    // The re-snap happens when the frame is produced, not inside the script.
    engine.flush_display_list(&mut page);
    assert_eq!(eval(&engine, &mut page, "String(document.getElementById('port').scrollTop)"), "80");
}

#[test]
fn a_re_snap_that_lays_out_again_does_not_recurse() {
    let (engine, mut page) = load(r#"
        <style>div{position:absolute;margin:0} #sc{width:400px;height:350px;overflow:scroll;scroll-snap-type:both mandatory} #space{width:1000px;height:1000px} #t{width:200px;height:200px;left:300px;top:300px}</style>
        <div id=sc><div id=space></div><div id=t></div></div>"#);
    eval(&engine, &mut page, "sc.style.writingMode='vertical-rl'; t.style.scrollSnapAlign='end start'; t.style.left='-315px'; 1");
    engine.flush_display_list(&mut page);
    eval(&engine, &mut page, "sc.scrollTo(-500, 0); 1");
    engine.flush_display_list(&mut page);
}
