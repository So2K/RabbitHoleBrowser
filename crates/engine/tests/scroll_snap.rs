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

#[test]
fn writing_mode_wrappers_snap_to_physical_margin_and_padding_edges() {
    for (mode, expected) in [
        ("horizontal-tb", "8,2,16,32"),
        ("vertical-lr", "8,2,16,32"),
        ("vertical-rl", "20,2,4,32"),
        ("sideways-lr", "8,28,16,6"),
    ] {
        let (engine, mut page) = load(&format!(r#"
            <style>
              #p {{ width:53px;height:61px;overflow:hidden;border:solid;border-width:2px 3px 4px 5px;
                     writing-mode:{mode};scroll-padding:1px 2px 3px 4px }}
              #area {{ width:200px;height:200px }}
              #a {{ margin:7px 8px 9px 10px;width:29px;height:27px;
                     scroll-snap-align:start;scroll-margin:1px 2px 3px 4px }}
            </style><div id=p><div id=area><div id=a></div></div></div>"#));
        eval(&engine, &mut page, "document.getElementById('p').style.scrollSnapType='both mandatory'");
        engine.flush_display_list(&mut page);
        let edges = eval(&engine, &mut page, r#"(() => {
            const p=document.getElementById('p').getBoundingClientRect();
            const r=document.getElementById('a').getBoundingClientRect();
            return [r.left-p.left-5,r.top-p.top-2,p.right-3-r.right,p.bottom-4-r.bottom].join();
        })()"#);
        assert_eq!(edges, expected, "{mode}");
    }
}

#[test]
fn oversized_areas_choose_their_own_start_only_along_the_oversized_axis() {
    let (engine, mut page) = load(r#"
        <div id=p style="position:relative;width:60px;height:60px;overflow:hidden">
          <div style="width:300px;height:300px"></div>
          <div style="position:absolute;left:100px;top:80px;width:80px;height:20px;
                      writing-mode:vertical-rl;direction:rtl;scroll-snap-align:start"></div>
        </div>"#);
    eval(&engine, &mut page, "document.getElementById('p').style.scrollSnapType='both mandatory'");
    engine.flush_display_list(&mut page);
    let at = eval(&engine, &mut page, r#"(() => {
        const p=document.getElementById('p');
        const read=()=>[p.scrollLeft,p.scrollTop].join();
        const initial=read();
        const moves=[39,40,95,110,180].map(x=>{p.scrollTo(x,0);return read()});
        return [initial,...moves].join('|');
    })()"#);
    assert_eq!(at, "120,80|120,80|100,80|100,80|110,80|120,80");
}

#[test]
fn snapping_uses_the_port_sweep_and_ignores_off_axis_targets() {
    // At 60 the target touches the requested port. Moving it a pixel
    // further removes it from the path of a horizontal-only scroll.
    for (snap, y, pad, margin, expected) in [
        ("x", 60, 0, 0, "100,100,110,120"),
        ("x", 61, 0, 0, "0,40,110,200"),
        ("x", 60, 5, 0, "0,40,110,200"),
        ("x", 60, 5, 5, "100,100,110,120"),
        ("both", 60, 0, 0, "100,100,110,120"),
        ("both", 61, 0, 0, "120,100,110,120"),
    ] {
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="position:relative;width:60px;height:60px;overflow:hidden;
                              scroll-snap-type:{snap} mandatory;scroll-padding-bottom:{pad}px">
              <div style="width:700px;height:300px"></div>
              <div style="position:absolute;left:100px;top:{y}px;width:80px;height:20px;
                          scroll-snap-align:end;scroll-margin-top:{margin}px"></div>
            </div>"#));
        let at = eval(&engine, &mut page, r#"(() => {
            const p=document.getElementById('p');
            return [0,40,110,200].map(x => { p.scrollTo(x, 0); return p.scrollLeft }).join();
        })()"#);
        assert_eq!(at, expected, "{snap} {y} pad={pad} margin={margin}");
    }
}

#[test]
fn an_area_without_cross_axis_alignment_must_already_be_visible() {
    for (y, expected) in [(60, "100,0"), (61, "20,0")] {
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="position:relative;width:60px;height:60px;overflow:hidden;scroll-snap-type:both mandatory">
              <div style="width:700px;height:300px"></div>
              <div style="position:absolute;left:100px;top:{y}px;width:40px;height:20px;scroll-snap-align:none start"></div>
            </div>"#));
        let at = eval(&engine, &mut page, "const p=document.getElementById('p'); p.scrollTo(20,0); [p.scrollLeft,p.scrollTop].join()");
        assert_eq!(at, expected);
    }
}
