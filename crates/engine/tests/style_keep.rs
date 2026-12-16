//! A busy page while it loads (web fonts arriving one after another, CSSOM
//! and constructed sheets, `<style>` and `<link>` elements appended and
//! edited, observers reading layout, a steady stream of DOM mutations) must
//! keep its style engine: a dropped engine makes the next flush restyle the
//! whole document.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

/// path → (content type, body, gated: answered only once the gate opens)
type Routes = HashMap<String, (String, Vec<u8>, bool)>;

/// Holds back the answers of gated routes until opened (so tests check
/// what happens while a request is pending without relying on timing).
#[derive(Clone, Default)]
#[allow(dead_code)]
struct Gate(Arc<(Mutex<bool>, Condvar)>);

impl Gate {
    fn open(&self) {
        let (open, changed) = self.0.as_ref();
        *open.lock().unwrap() = true;
        changed.notify_all();
    }

    fn wait(&self) -> bool {
        let (open, changed) = self.0.as_ref();
        let (open, _) = changed
            .wait_timeout_while(open.lock().unwrap(), Duration::from_secs(30), |open| !*open)
            .unwrap();
        *open
    }
}

/// A loopback HTTP server answering each request on its own thread.
fn serve(routes: Routes) -> (String, Gate) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let routes = Arc::new(routes);
    let gate = Gate::default();
    let held = gate.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let routes = routes.clone();
            let gate = held.clone();
            std::thread::spawn(move || {
                stream.set_read_timeout(Some(Duration::from_secs(5))).ok();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut first = String::new();
                if reader.read_line(&mut first).is_err() {
                    return;
                }
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                }
                let path = first.split_whitespace().nth(1).unwrap_or("/").split('?').next().unwrap().to_string();
                let (status, mime, body, gated) = match routes.get(&path) {
                    Some((m, b, g)) => (200, m.as_str(), b.as_slice(), *g),
                    None => (404, "text/plain", &b"not found"[..], false),
                };
                if gated && !gate.wait() {
                    return;
                }
                let _ = write!(stream, "HTTP/1.1 {status} OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(body);
            });
        }
    });
    (origin, gate)
}

fn route(routes: &mut Routes, path: &str, mime: &str, body: impl Into<Vec<u8>>, gated: bool) {
    routes.insert(path.into(), (mime.into(), body.into(), gated));
}

fn open(origin: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.loader.load_images = false;
    let vp = Viewport { width: 800.0, height: 600.0 };
    let url = Url::parse(&format!("{origin}/")).unwrap();
    let loaded = engine.loader.load(&url.to_string(), vp).expect("page loads");
    let page = engine.build_page(loaded, vp);
    (engine, page)
}

fn eval(engine: &Engine, page: &mut Page, js: &str) -> String {
    engine.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

fn busy_site() -> String {
    let mut routes = Routes::new();
    route(&mut routes, "/", "text/html", include_str!("../../../tests/pages/style-keep/busy-load.html"), false);
    route(&mut routes, "/link.css", "text/css", include_str!("../../../tests/pages/style-keep/link.css"), false);
    route(&mut routes, "/font.ttf", "font/ttf", include_bytes!("../../../assets/fonts/DejaVuSerif-Bold.ttf").to_vec(), false);
    serve(routes).0
}

/// Run the whole scripted load of the synthetic page; returns the counters.
fn run_busy_page() -> (Engine, Page) {
    let origin = busy_site();
    let (engine, mut page) = open(&origin);
    let deadline = Instant::now() + Duration::from_secs(60);
    while eval(&engine, &mut page, "String(window.__sk.done)") != "true" {
        assert!(Instant::now() < deadline, "page did not finish");
        let _ = engine.tick(&mut page);
        engine.restyle(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
    for _ in 0..40 {
        let _ = engine.tick(&mut page);
        std::thread::sleep(Duration::from_millis(5));
    }
    engine.restyle(&mut page);
    (engine, page)
}

fn verify_every_flush() {
    // Every incremental flush is compared with a fresh full restyle.
    std::env::set_var("RH_VERIFY_INCREMENTAL", "1");
}

#[test]
fn busy_page_keeps_its_style_engine() {
    verify_every_flush();
    let (engine, mut page) = run_busy_page();
    let s = page.incr.stats.clone();
    eprintln!("SK stats: {s:?}");
    eprintln!("SK page: {}", eval(&engine, &mut page, "JSON.stringify(window.__sk)"));
    let sk = eval(&engine, &mut page, "JSON.stringify(window.__sk)");
    assert!(sk.contains("\"done\":true") && sk.contains("\"fonts\":8"), "the page ran its whole script: {sk}");
    assert_eq!(s.engine_drops_sheets + s.engine_drops_fonts + s.engine_drops_color, 0, "no style engine dropped: {s:?}");
    assert!(s.style_full_no_engine <= 2, "only the first pass builds an engine: {s:?}");
    if let Err(e) = engine.check_incremental(&mut page) {
        panic!("{e}");
    }
}

fn load(html: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    engine.loader.load_scripts = false;
    engine.loader.load_images = false;
    engine.loader.load_fonts = false;
    let url = Url::parse("https://example.test/").unwrap();
    let page = engine.load_html(html, url, Viewport { width: 800.0, height: 600.0 });
    (engine, page)
}

fn check(engine: &Engine, page: &mut Page, what: &str) {
    engine.restyle(page);
    if let Err(e) = engine.check_incremental(page) {
        panic!("{what}: {e}");
    }
}

fn add_style(page: &mut Page, css: &str) -> rabbithole_engine::dom::NodeId {
    let head = page.doc.head().unwrap();
    let st = page.doc.create_element("style", vec![]);
    let t = page.doc.create_text(css);
    page.doc.append_child(st, t);
    page.doc.append_child(head, st);
    st
}

fn set_style_text(page: &mut Page, st: rabbithole_engine::dom::NodeId, css: &str) {
    let t = page.doc.first_child(st).unwrap();
    page.doc.set_char_data(t, css);
}

/// Sheets that change, appear and disappear keep the style engine; each
/// result equals a fresh full restyle.
#[test]
fn sheet_changes_keep_the_engine_and_match_a_full_restyle() {
    verify_every_flush();
    let (engine, mut page) = load(
        r#"<html><head><style id="s1">.a { color: red } .b { margin-left: 3px } #c { padding: 1px }</style></head><body>
        <p class="a" id="p1">one</p><p class="b" id="p2">two</p><p class="a b" id="c">three</p><div id="anim" style="animation: kf 1s infinite">four</div>
        </body></html>"#,
    );
    check(&engine, &mut page, "initial");
    let s1 = page.doc.element_by_id("s1").unwrap();
    let full0 = page.incr.stats.style_full;

    // Text grows (CSS-in-JS appends rules to one <style>).
    set_style_text(&mut page, s1, ".a { color: red } .b { margin-left: 3px } #c { padding: 1px } .d { margin-top: 9px } p { font-size: 20px }");
    check(&engine, &mut page, "grown text");
    set_style_text(&mut page, s1, ".a { color: red } .b { margin-left: 3px } #c { padding: 1px } .d { margin-top: 9px } p { font-size: 20px } .a { color: blue }");
    check(&engine, &mut page, "grown again");
    // A declaration of an existing rule changes.
    set_style_text(&mut page, s1, ".a { color: green } .b { margin-left: 3px } #c { padding: 1px } .d { margin-top: 9px } p { font-size: 20px } .a { color: blue }");
    check(&engine, &mut page, "changed declaration");
    // Two rules swap places (cascade order).
    set_style_text(&mut page, s1, ".a { color: blue } .b { margin-left: 3px } #c { padding: 1px } .d { margin-top: 9px } p { font-size: 20px } .a { color: green }");
    check(&engine, &mut page, "swapped rules");
    // A rule disappears.
    set_style_text(&mut page, s1, ".a { color: blue } #c { padding: 1px } p { font-size: 20px } .a { color: green }");
    check(&engine, &mut page, "removed rules");
    let c = page.doc.element_by_id("c").unwrap();
    assert_eq!(page.styles.get(c).unwrap().padding.top, rabbithole_engine::style::Length::Px(1.0));

    // Identical sheets twice, then one of them removed.
    let d1 = add_style(&mut page, ".e { margin-bottom: 4px } p { text-indent: 5px }");
    check(&engine, &mut page, "first copy");
    let d2 = add_style(&mut page, ".e { margin-bottom: 4px } p { text-indent: 5px }");
    check(&engine, &mut page, "identical copy");
    page.doc.detach(d1);
    check(&engine, &mut page, "first copy removed");
    page.doc.detach(d2);
    check(&engine, &mut page, "both removed");

    // @font-face sheets (fonts are not fetched here).
    let f = add_style(&mut page, "@font-face { font-family: 'Late A'; src: url(a.ttf) } .a { font-family: 'Late A', sans-serif }");
    check(&engine, &mut page, "font-face sheet");
    set_style_text(&mut page, f, "@font-face { font-family: 'Late A'; src: url(a.ttf) } @font-face { font-family: 'Late B'; src: url(b.ttf) } .a { font-family: 'Late A', sans-serif }");
    check(&engine, &mut page, "second font-face");
    // @media inside a new sheet.
    add_style(&mut page, "@media (min-width: 100px) { .b { outline-width: 2px } } @media (max-width: 10px) { .b { outline-width: 9px } }");
    check(&engine, &mut page, "media sheet");
    assert_eq!(page.incr.stats.engine_drops_sheets, 0, "{:?}", page.incr.stats);
    assert_eq!(page.incr.stats.style_full, full0, "{:?}", page.incr.stats);

    // @keyframes a running element names: every element is checked again.
    let k = add_style(&mut page, "@keyframes kf { from { opacity: 1 } to { opacity: 0.5 } }");
    check(&engine, &mut page, "keyframes of a used name");
    set_style_text(&mut page, k, "@keyframes kf { from { opacity: 0.2 } to { opacity: 0.4 } } @keyframes other { to { opacity: 0 } }");
    check(&engine, &mut page, "keyframes changed");
    assert_eq!(page.incr.stats.engine_drops_sheets, 0, "{:?}", page.incr.stats);

    // @keyframes inside an inactive @media group still count for lookups: an
    // element naming them must be styled again (a full pass).
    let sp = page.doc.create_element("div", vec![]);
    page.doc.set_attr(sp, "style", Some("animation: spin2 1s infinite; width: 3ch"));
    let body_el = page.doc.element_by_id("p1").unwrap();
    let parent = page.doc.parent(body_el).unwrap();
    page.doc.insert_before(parent, sp, None);
    check(&engine, &mut page, "animated element");
    let full_before = page.incr.stats.style_full;
    let ik = add_style(&mut page, "@media print { @keyframes spin2 { from { opacity: 1 } to { opacity: 0.3 } } }");
    check(&engine, &mut page, "keyframes in an inactive group");
    assert!(page.incr.stats.style_full > full_before, "keyframes of a used name in an inactive group restyle everything: {:?}", page.incr.stats);
    let full_before = page.incr.stats.style_full;
    set_style_text(&mut page, ik, "@media print { @keyframes spin2 { from { opacity: 1 } to { opacity: 0.6 } } }");
    check(&engine, &mut page, "inactive keyframes edited");
    assert!(page.incr.stats.style_full > full_before, "{:?}", page.incr.stats);
    page.doc.detach(sp);
    check(&engine, &mut page, "animated element removed");

    // A descriptor change of an existing @font-face (unicode-range only)
    // leaves styles equal to a full computation (`ch` units follow the font).
    let ur = add_style(&mut page, "@font-face { font-family: 'Late C'; src: url(c.ttf); unicode-range: U+0-7F } .ur { font-family: 'Late C', monospace; width: 5ch }");
    let urel = page.doc.create_element("div", vec![]);
    page.doc.set_attr(urel, "class", Some("ur"));
    page.doc.insert_before(parent, urel, None);
    check(&engine, &mut page, "face with unicode-range");
    set_style_text(&mut page, ur, "@font-face { font-family: 'Late C'; src: url(c.ttf); unicode-range: U+400-4FF } .ur { font-family: 'Late C', monospace; width: 5ch }");
    check(&engine, &mut page, "unicode-range changed");
    assert_eq!(page.incr.stats.engine_drops_sheets, 0, "{:?}", page.incr.stats);

    // Rules inside @container (CSS-in-JS emits them), added and changed.
    let cq = add_style(&mut page, ".box { container-type: inline-size; width: 300px } .in { color: olive }");
    check(&engine, &mut page, "container sheet");
    set_style_text(&mut page, cq, ".box { container-type: inline-size; width: 300px } .in { color: olive } @container (min-width: 100px) { .in { margin-left: 11px } .p1 { padding-left: 2px } }");
    let body = page.doc.element_by_id("p1").unwrap();
    let box_ = page.doc.create_element("div", vec![]);
    page.doc.set_attr(box_, "class", Some("box"));
    let inner = page.doc.create_element("span", vec![]);
    page.doc.set_attr(inner, "class", Some("in"));
    page.doc.append_child(box_, inner);
    let parent = page.doc.parent(body).unwrap();
    page.doc.insert_before(parent, box_, None);
    check(&engine, &mut page, "container rule added");
    set_style_text(&mut page, cq, ".box { container-type: inline-size; width: 300px } .in { color: olive } @container (min-width: 500px) { .in { margin-left: 11px } .p1 { padding-left: 2px } }");
    check(&engine, &mut page, "container query changed");
    page.doc.set_attr(box_, "style", Some("width: 600px"));
    check(&engine, &mut page, "container resized");
    assert_eq!(page.incr.stats.engine_drops_sheets, 0, "{:?}", page.incr.stats);

    // What the patch cannot follow falls back to a full restyle, still right.
    add_style(&mut page, "@layer base { .a { color: purple } } .b { color: teal }");
    check(&engine, &mut page, "layers");
    add_style(&mut page, "* { outline-width: 1px }");
    check(&engine, &mut page, "universal");
    assert!(page.incr.stats.engine_drops_sheets >= 1);
}
