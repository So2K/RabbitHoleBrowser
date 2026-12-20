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
fn viewport_scroll_into_view_uses_root_padding_and_the_target_scroll_area() {
    let (engine, mut page) = load(r#"
        <style>
          html { scroll-padding:10% 12.5% 15% 5% }
          body { scroll-padding:90px }
          #a { position:absolute;left:1300px;top:1050px;width:50px;height:80px;
               scroll-margin:20px 30px 40px -10px }
        </style>
        <div style="width:2500px;height:2000px"></div><div id=a></div>"#);
    let at = eval(&engine, &mut page, r#"(() => {
        const a = document.getElementById('a');
        return ['nearest','start','nearest','center','end'].map(v => {
            a.scrollIntoView({block:v,inline:v});
            return [scrollX,scrollY].join();
        }).join('|');
    })()"#);
    assert_eq!(at, "680,660|1270,970|1270,970|975,815|680,660");
}

#[test]
fn viewport_scroll_into_view_starts_an_oversized_area_at_the_requested_edge() {
    let (engine, mut page) = load(r#"
        <style>
          html { scroll-snap-type:block mandatory; scroll-padding:25%; overflow:hidden }
          #a { margin-bottom:120vh; height:24px; scroll-margin:25vh; scroll-snap-align:start }
        </style>
        <div style="height:180vh"></div><div id=a></div>"#);
    let at = eval(&engine, &mut page, r#"(() => {
        const a = document.getElementById('a');
        return ['start','nearest','center','end'].map(block => {
            a.scrollIntoView({block});
            return scrollY;
        }).join();
    })()"#);
    assert_eq!(at, "780,780,792,804");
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
