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

#[test]
fn signed_scroll_offsets_move_content_in_physical_axes_and_survive_layout() {
    for (mode, rtl, x, y) in [
        ("horizontal-tb", false, 1, 1), ("horizontal-tb", true, -1, 1),
        ("vertical-lr", false, 1, 1), ("vertical-lr", true, 1, -1),
        ("vertical-rl", false, -1, 1), ("vertical-rl", true, -1, -1),
        ("sideways-lr", false, 1, -1), ("sideways-lr", true, 1, 1),
    ] {
        let dir = if rtl { "rtl" } else { "ltr" };
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="overflow:hidden;width:90px;height:70px;writing-mode:{mode};direction:{dir}">
              <div id=a style="width:250px;height:190px"></div>
            </div>"#));
        let result = eval(&engine, &mut page, &format!(r#"(() => {{
            const p=document.getElementById('p'), a=document.getElementById('a'), x={x}, y={y};
            const origin=()=>Object.is(p.scrollLeft,0)&&Object.is(p.scrollTop,0);
            const initiallyZero=origin();
            const before=a.getBoundingClientRect();
            p.scrollLeft=x*61;
            p.scrollTop=y*47;
            const r=a.getBoundingClientRect();
            const motion=[r.x===before.x-x*61, r.y===before.y-y*47];
            p.style.border='3px solid';
            const after=[p.scrollLeft===x*61, p.scrollTop===y*47];
            p.scrollBy(x*13,y*11);
            const more=[p.scrollLeft===x*74, p.scrollTop===y*58];
            p.scrollTo(x*1000,y*1000);
            const limits=[p.scrollLeft===x*160, p.scrollTop===y*120, p.scrollWidth, p.scrollHeight];
            p.scrollTo(-x*10,-y*10);
            return [...motion,...after,...more,...limits,initiallyZero,origin()].join();
        }})()"#));
        assert_eq!(result, "true,true,true,true,true,true,true,true,250,190,true,true", "{mode}/{dir}");
    }
}

#[test]
fn signed_scroll_into_view_reaches_the_left_edge_and_obeys_zoom_and_clip() {
    for style in ["direction:rtl", "writing-mode:vertical-rl"] {
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="overflow:hidden;width:100px;height:50px;zoom:2;{style}">
              <div style="width:300px;height:50px;position:relative">
                <div id=t style="position:absolute;left:0;top:0;width:30px;height:20px"></div>
              </div>
            </div>"#));
        let result = eval(&engine, &mut page, r#"(() => {
            const p=document.getElementById('p'), t=document.getElementById('t');
            t.scrollIntoView({block:'end',inline:'end'});
            const reached=[p.scrollLeft,p.scrollTop,t.getBoundingClientRect().left===p.getBoundingClientRect().left];
            p.style.overflow='clip';
            p.scrollTo(-200,0);
            return [...reached,p.scrollLeft,p.scrollTop].join();
        })()"#);
        assert_eq!(result, "-200,0,true,0,0", "{style}");
    }
}

#[test]
fn signed_scroll_ranges_use_reversed_flex_flow_and_start_the_timeline_at_zero() {
    use rabbithole_engine::timelines::{self, Axis, Scroller};
    for (direction, axis, offset) in [
        ("row-reverse", Axis::X, (-60., 0.)),
        ("column-reverse", Axis::Y, (0., -60.)),
    ] {
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="display:flex;flex-direction:{direction};overflow:auto;width:80px;height:80px">
              <div style="flex:none;width:200px;height:200px"></div>
            </div>"#));
        let port = page.doc.element_by_id("p").unwrap();
        let progress = |page: &Page| timelines::scroll_state(page, Scroller::Node(port), axis).unwrap().progress();
        assert_eq!(progress(&page), Some(0.), "{direction}");
        assert!(engine.set_element_scroll(&mut page, port, offset.0, offset.1), "{direction}");
        assert_eq!(engine.element_scroll(&page, port).unwrap().0, offset);
        assert_eq!(progress(&page), Some(0.5), "{direction}");
        assert!(engine.set_element_scroll(&mut page, port, -1000., -1000.), "{direction}");
        assert_eq!(progress(&page), Some(1.), "{direction}");
    }
}

#[test]
fn signed_scroll_state_reports_physical_edges_of_a_turned_container() {
    let (engine, mut page) = load(r#"
        <style>
          #p { writing-mode:vertical-rl; overflow:auto; width:80px; height:100px; container-type:scroll-state }
          #a { width:240px; height:100px; --left:no; --right:no }
          @container scroll-state(scrollable: left) { #a { --left:yes } }
          @container scroll-state(scrollable: right) { #a { --right:yes } }
        </style>
        <div id=p><div id=a></div></div>"#);
    let read = r#"(() => {
        const s=getComputedStyle(document.getElementById('a'));
        return ['--left','--right'].map(k=>s.getPropertyValue(k).trim()).join();
    })()"#;
    assert_eq!(eval(&engine, &mut page, read), "yes,no");
    let p = page.doc.element_by_id("p").unwrap();
    assert!(engine.set_element_scroll(&mut page, p, -80., 0.));
    assert_eq!(eval(&engine, &mut page, read), "yes,yes");
    assert!(engine.set_element_scroll(&mut page, p, -160., 0.));
    assert_eq!(eval(&engine, &mut page, read), "no,yes");
}

#[test]
fn clipping_one_scroll_axis_blocks_script_offsets_without_shrinking_the_area() {
    for (mode, rtl, x, y) in [
        ("horizontal-tb", false, 1, 1), ("horizontal-tb", true, -1, 1),
        ("vertical-lr", false, 1, 1), ("vertical-lr", true, 1, -1),
        ("vertical-rl", false, -1, 1), ("vertical-rl", true, -1, -1),
        ("sideways-lr", false, 1, -1), ("sideways-lr", true, 1, 1),
    ] {
        let dir = if rtl { "rtl" } else { "ltr" };
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="width:100px;height:80px;writing-mode:{mode};direction:{dir};overflow:clip scroll">
              <div style="width:300px;height:270px"></div>
            </div>"#));
        let result = eval(&engine, &mut page, &format!(r#"(() => {{
            const p=document.getElementById('p');
            const position=()=>[p.scrollLeft*{x},p.scrollTop*{y}].join();
            const check=()=>{{
                p.scrollTo(40*{x},50*{y});
                const a=position();
                p.scrollBy(20*{x},20*{y});
                const b=position();
                p.scrollLeft=300*{x};
                p.scrollTop=300*{y};
                return [a,b,position(),p.scrollWidth,p.scrollHeight].join('|');
            }};
            const one=check();
            p.style.overflow='hidden clip';
            const changed=position(), two=check();
            p.style.overflow='auto hidden';
            return [one,changed,two,check()].join('/');
        }})()"#));
        assert_eq!(result, "0,50|0,70|0,190|300|270/0,0/40,0|60,0|200,0|300|270/40,50|60,70|200,190|300|270", "{mode}/{dir}");
    }
}

#[test]
fn clipping_one_axis_still_allows_scroll_into_view_and_snap_on_the_other() {
    for zoom in [1, 2] {
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="zoom:{zoom};width:100px;height:80px;overflow:clip hidden;scroll-snap-type:both mandatory">
              <div style="position:relative;width:300px;height:270px">
                <div id=a style="position:absolute;left:120px;top:130px;width:30px;height:30px;scroll-snap-align:start"></div>
              </div>
            </div>"#));
        let got = eval(&engine, &mut page, r#"(() => {
            const a=document.getElementById('a'), p=document.getElementById('p');
            a.scrollIntoView({block:'start',inline:'start'});
            return [p.scrollLeft,p.scrollTop,p.scrollWidth,p.scrollHeight].join();
        })()"#);
        assert_eq!(got, "0,130,300,270", "zoom {zoom}");
    }
}

#[test]
fn scroll_into_view_combines_physical_scroll_margins_and_percentage_insets() {
    for zoom in [1, 2] {
        let (engine, mut page) = load(&format!(r#"
            <div id=p style="zoom:{zoom};width:200px;height:120px;overflow:hidden;
                 border:solid 3px;scroll-padding:10% 12px 10px 5%">
              <div style="width:500px;height:400px;position:relative">
                <div id=t style="position:absolute;left:230px;top:170px;width:60px;height:40px;
                     scroll-margin:7px 11px 13px 9px"></div>
              </div>
            </div>"#));
        let result = eval(&engine, &mut page, r#"(() => {
            const p=document.getElementById('p'), t=document.getElementById('t');
            const to=how=>{
                t.scrollIntoView({block:how,inline:how});
                return [p.scrollLeft,p.scrollTop].join();
            };
            const ends=[to('nearest'),to('start'),to('end'),to('center'),to('nearest')];
            t.style.scrollMarginLeft='-4px';
            ends.push(to('start'));
            t.style.scrollMargin='0';
            p.style.scrollPadding='auto';
            ends.push(to('start'));
            return ends.join('|');
        })()"#);
        assert_eq!(result, "113,113|211,151|113,113|162,132|162,132|224,151|230,170", "zoom={zoom}");
    }
}

#[test]
fn scroll_into_view_uses_physical_insets_even_when_both_axes_are_reversed() {
    let (engine, mut page) = load(r#"
        <div id=p style="width:200px;height:120px;overflow:hidden;writing-mode:vertical-rl;
             direction:rtl;border:solid 3px;scroll-padding:10% 12px 10px 5%">
          <div style="width:500px;height:400px;position:relative">
            <div id=t style="position:absolute;right:230px;bottom:170px;width:60px;height:40px;
                 scroll-margin:7px 11px 13px 9px"></div>
          </div>
        </div>"#);
    let result = eval(&engine, &mut page, r#"(() => {
        const p=document.getElementById('p'), t=document.getElementById('t');
        return ['start','end'].map(how=>{
            t.scrollIntoView({block:how,inline:how});
            return [p.scrollLeft,p.scrollTop].join();
        }).join('|');
    })()"#);
    assert_eq!(result, "-207,-147|-109,-109");
}

#[test]
fn nearest_stops_only_at_real_scroll_containers_even_without_overflow() {
    for (style, nearest, all) in [
        ("overflow:auto", "0,120,150", "150,120,0"),
        ("overflow:hidden", "0,120,150", "150,120,0"),
        ("overflow:clip", "270,0,0", "270,0,0"),
        ("overflow:visible", "270,0,0", "270,0,0"),
        ("overflow:hidden;display:contents", "270,0,0", "270,0,0"),
        ("overflow:hidden;display:inline", "270,0,0", "270,0,0"),
        ("overflow:hidden;display:inline-block", "0,120,150", "150,120,0"),
        ("overflow:hidden;height:300px", "0,0,270", "270,0,0"),
    ] {
        let (engine, mut page) = load(&format!(r#"
            <div id=outer style="width:240px;height:80px;overflow:auto;line-height:0">
              <div style="height:150px"></div>
              <div id=inner style="width:180px;height:70px;{style}">
                <div style="height:120px"></div>
                <div id=t style="width:20px;height:16px"></div>
                <div style="height:100px"></div>
              </div>
              <div style="height:400px"></div>
            </div>"#));
        let result = eval(&engine, &mut page, r#"(() => {
            const outer=document.getElementById('outer'), inner=document.getElementById('inner');
            const t=document.getElementById('t');
            return ['nearest','all',undefined].map(container=>{
                outer.scrollTop=inner.scrollTop=0;
                t.scrollIntoView({block:'start',container});
                return [outer.scrollTop,inner.scrollTop,t.getBoundingClientRect().top].join();
            }).join('|');
        })()"#);
        assert_eq!(result, format!("{nearest}|{all}|{all}"), "{style}");
    }
}

#[test]
fn an_invalid_scroll_into_view_container_is_rejected_before_moving_the_target() {
    let (engine, mut page) = load(r#"
        <div id=p style="height:80px;overflow:auto">
          <div style="height:180px"></div><div id=t>target</div>
        </div>"#);
    let at = eval(&engine, &mut page, r#"(() => {
        const t=document.getElementById('t'), order=[];
        try {
            t.scrollIntoView({
                get block(){ order.push('block'); return 'start' },
                get inline(){ order.push('inline'); return 'center' },
                get container(){ order.push('container'); return 'outer' }
            });
        } catch(e) { order.push(e.name) }
        order.push(document.getElementById('p').scrollTop);
        return order.join();
    })()"#);
    assert_eq!(at, "block,container,TypeError,0");
}
