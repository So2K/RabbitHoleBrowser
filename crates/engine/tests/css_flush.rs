//! The CSSOM shim pushes sheet changes to the style engine lazily and parses
//! CSS text in script. Work must follow real changes, not the number of DOM
//! calls or element re-creations.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(html: &str) -> (Engine, Page) {
    load_at(html, "https://example.test/")
}

/// Load with `base` as the page URL (same-origin sheets from a local server).
fn load_at(html: &str, base: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let page = e.load_html(html, Url::parse(base).unwrap(), Viewport { width: 800.0, height: 600.0 });
    (e, page)
}

fn eval(e: &Engine, page: &mut Page, js: &str) -> String {
    e.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

/// [split calls, parses, flushes, sheet texts sent, rule texts serialized]
fn counts() -> [u64; 5] {
    rabbithole_engine::script::cssom_counts()
}

fn since(a: [u64; 5]) -> [u64; 5] {
    let b = counts();
    [b[0] - a[0], b[1] - a[1], b[2] - a[2], b[3] - a[3], b[4] - a[4]]
}

const BIG: &str = "var big = Array.from({ length: 300 }, (_, i) => `.c${i} { color: red; margin-left: ${i}px }`).join('\\n'); 1";

#[test]
fn the_counters_are_not_visible_to_pages() {
    let (e, mut page) = load("<!doctype html><p>x</p>");
    let r = eval(
        &e,
        &mut page,
        "[typeof __rhNative, Object.getOwnPropertySymbols(CSSStyleSheet).length, Object.getOwnPropertySymbols(CSSStyleSheet.prototype).length, \
         typeof CSSStyleSheet[Symbol.for('rabbithole.cssomStats')], Object.getOwnPropertyNames(CSSStyleSheet).join()].join('|')",
    );
    assert_eq!(r, "undefined|0|1|undefined|length,name,prototype");
}

#[test]
fn dom_calls_without_sheet_changes_do_no_sheet_work() {
    let (e, mut page) = load("<!doctype html><div id=d>x</div>");
    eval(&e, &mut page, BIG);
    eval(
        &e,
        &mut page,
        "for (let i = 0; i < 50; i++) { const s = document.createElement('style'); s.textContent = big + '.k{}' + i; document.head.appendChild(s); s.sheet.cssRules.length; } 1",
    );
    let a = counts();
    eval(
        &e,
        &mut page,
        "const d = document.getElementById('d'); \
         for (let i = 0; i < 200; i++) { d.getBoundingClientRect(); d.classList.toggle('x'); d.appendChild(document.createElement('i')); d.offsetWidth; getComputedStyle(d).color; } 1",
    );
    assert_eq!(since(a), [0, 0, 0, 0, 0]);
}

#[test]
fn identical_style_text_is_parsed_once() {
    let (e, mut page) = load("<!doctype html><p id=p>x</p>");
    eval(&e, &mut page, BIG);
    let a = counts();
    let r = eval(
        &e,
        &mut page,
        "const sheets = []; \
         for (let i = 0; i < 20; i++) { const s = document.createElement('style'); s.textContent = big; document.head.appendChild(s); sheets.push(s.sheet); s.sheet.cssRules.length; } \
         [new Set(sheets.map((s) => s.cssRules[5])).size, sheets[3].cssRules[7].cssText].join('|')",
    );
    // One parse for the shared text; every sheet still owns its rule objects.
    assert_eq!(r, "20|.c7 { color: red; margin-left: 7px; }");
    let d = since(a);
    assert_eq!((d[0], d[1]), (20, 1), "split calls and parses: {d:?}");
}

#[test]
fn inserting_rules_serializes_only_what_changed() {
    let (e, mut page) = load("<!doctype html><style id=s></style><p id=p class=c150>x</p>");
    eval(&e, &mut page, BIG);
    eval(
        &e,
        &mut page,
        "var s = document.getElementById('s'); s.textContent = big; var p = document.getElementById('p'); \
         var sheet = s.sheet; sheet.cssRules.length; p.getBoundingClientRect(); 1",
    );
    let a = counts();
    let r = eval(
        &e,
        &mut page,
        "for (let i = 0; i < 100; i++) { sheet.insertRule(`#p { padding-left: ${i}px }`, sheet.cssRules.length); p.getBoundingClientRect(); } \
         [getComputedStyle(p).paddingLeft, getComputedStyle(p).marginLeft].join('|')",
    );
    assert_eq!(r, "99px|150px");
    let d = since(a);
    // 100 flushes, 100 changed texts; the first serializes the 300 rules
    // parsed from the text, each later one only the rule just inserted.
    assert_eq!((d[2], d[3], d[4]), (100, 100, 400), "{d:?}");
}

#[test]
fn setting_a_declaration_to_its_value_changes_nothing() {
    let (e, mut page) = load("<!doctype html><style id=s>#p { color: rgb(255, 0, 0); margin-left: 4px }</style><p id=p>x</p>");
    eval(
        &e,
        &mut page,
        "var p = document.getElementById('p'); var rule = document.getElementById('s').sheet.cssRules[0]; p.getBoundingClientRect(); 1",
    );
    let a = counts();
    let order = eval(
        &e,
        &mut page,
        "rule.style.setProperty('color', 'rgb(255, 0, 0)'); rule.style.color = 'rgb(255, 0, 0)'; p.getBoundingClientRect(); rule.style.cssText",
    );
    assert_eq!(order, "color: rgb(255, 0, 0); margin-left: 4px;");
    let same = since(a);
    assert_eq!((same[2], same[3]), (0, 0), "{same:?}");
    let c = eval(&e, &mut page, "rule.style.color = 'rgb(0, 0, 255)'; getComputedStyle(p).color");
    assert_eq!(c, "rgb(0, 0, 255)");
    assert_eq!(since(a)[3], 1);
}

#[test]
fn a_rule_edit_inside_a_group_reaches_rendering_after_the_text_was_cached() {
    let (e, mut page) = load("<!doctype html><style id=s>@media screen { #p { color: rgb(255, 0, 0) } } #q { margin-left: 3px }</style><p id=p>x</p><p id=q>y</p>");
    let r = eval(
        &e,
        &mut page,
        "const sheet = document.getElementById('s').sheet; const p = document.getElementById('p'); \
         const out = [getComputedStyle(p).color]; \
         sheet.insertRule('#q { margin-left: 9px }', 2); out.push(getComputedStyle(document.getElementById('q')).marginLeft); \
         sheet.cssRules[0].cssRules[0].style.color = 'rgb(0, 128, 0)'; out.push(getComputedStyle(p).color); \
         sheet.cssRules[0].insertRule('#p { margin-left: 5px }', 1); out.push(getComputedStyle(p).marginLeft); \
         sheet.deleteRule(0); out.push(getComputedStyle(p).color); \
         out.join('|')",
    );
    assert_eq!(r, "rgb(255, 0, 0)|9px|rgb(0, 128, 0)|5px|rgb(0, 0, 0)");
}

/// Microbenchmark (run with --ignored --nocapture): 50 sheets of 300 rules;
/// DOM calls, then insertRule + geometry reads, then re-created sheets.
#[test]
#[ignore]
fn bench_dom_calls_with_many_sheets() {
    let (e, mut page) = load("<!doctype html><div id=d>x</div>");
    eval(&e, &mut page, BIG);
    eval(
        &e,
        &mut page,
        "for (let i = 0; i < 50; i++) { const s = document.createElement('style'); s.textContent = big; document.head.appendChild(s); } \
         for (const s of document.styleSheets) s.cssRules.length; 1",
    );
    let t = std::time::Instant::now();
    eval(&e, &mut page, "var d = document.getElementById('d'); for (let i = 0; i < 2000; i++) { d.getBoundingClientRect(); d.classList.toggle('x'); d.offsetWidth; } 1");
    let plain = t.elapsed();
    let t = std::time::Instant::now();
    eval(&e, &mut page, "var sh = document.styleSheets[7]; for (let i = 0; i < 300; i++) { sh.insertRule(`.z${i} { top: ${i}px }`, sh.cssRules.length); d.getBoundingClientRect(); } 1");
    let insert = t.elapsed();
    let t = std::time::Instant::now();
    eval(&e, &mut page, "for (let i = 0; i < 20; i++) { const s = document.createElement('style'); s.textContent = big; document.head.appendChild(s); s.sheet.cssRules.length; d.getBoundingClientRect(); } 1");
    let recreate = t.elapsed();
    let t = std::time::Instant::now();
    eval(&e, &mut page, "for (let i = 0; i < 300; i++) { sh.insertRule(`.y${i} { top: ${i}px }`, sh.cssRules.length); } d.getBoundingClientRect(); 1");
    let batched = t.elapsed();
    let t = std::time::Instant::now();
    eval(&e, &mut page, "for (let i = 0; i < 300; i++) { sh.insertRule(`.x${i} { top: ${i}px }`, sh.cssRules.length); } 1");
    let insert_only = t.elapsed();
    let t = std::time::Instant::now();
    eval(&e, &mut page, "for (let i = 0; i < 300; i++) { d.style.top = i + 'px'; d.getBoundingClientRect(); } 1");
    let style_attr = t.elapsed();
    println!("BENCH2 batched_300={batched:?} insert_only_300={insert_only:?} inline_style_read_300={style_attr:?}");
    println!("BENCH plain_dom_2000={plain:?} insert_300={insert:?} recreate_20={recreate:?}");
}

/// Serve `routes` (path -> (delay in ms, status, body)) on a loopback port.
fn serve(routes: Vec<(&'static str, u64, u16, &'static str)>) -> u16 {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let routes = routes.clone();
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let (delay, status, body) = routes.iter().find(|r| r.0 == path).map(|r| (r.1, r.2, r.3)).unwrap_or((0, 404, ""));
                std::thread::sleep(std::time::Duration::from_millis(delay));
                let _ = write!(s, "HTTP/1.1 {status} X\r\nContent-Type: text/css\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    port
}


#[test]
fn re_enabling_a_link_sheet_that_was_never_read_brings_its_rules_back() {
    let port = serve(vec![("/l.css", 0, 200, "#p { margin-left: 7px }")]);
    let (e, mut page) = load_at(&format!("<!doctype html><link id=l rel=stylesheet href=\"http://127.0.0.1:{port}/l.css\"><p id=p>x</p>"), &format!("http://127.0.0.1:{port}/"));
    let r = eval(
        &e,
        &mut page,
        "const p = document.getElementById('p'); const sheet = document.getElementById('l').sheet; const out = [getComputedStyle(p).marginLeft]; \
         sheet.disabled = true; out.push(getComputedStyle(p).marginLeft); \
         sheet.disabled = false; out.push(getComputedStyle(p).marginLeft); \
         out.push(sheet.cssRules.length); out.join('|')",
    );
    assert_eq!(r, "7px|0px|7px|1");
}

#[test]
fn an_inline_style_value_with_blocks_left_open_is_closed_by_the_end_of_the_input() {
    let (e, mut page) = load("<!doctype html><body style='margin:0'><div id=a style='width:10px;height:10px'></div><script></script>");
    eval(&e, &mut page, "document.getElementById('a').style.transform = 'translateX(40px'; 1");
    assert_eq!(eval(&e, &mut page, "document.getElementById('a').style.transform"), "translateX(40px)");
    assert_eq!(eval(&e, &mut page, "String(document.getElementById('a').getBoundingClientRect().left)"), "40");
}
