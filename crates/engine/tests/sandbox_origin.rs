//! A sandboxed `<iframe>` without `allow-same-origin` has an opaque origin:
//! no access to the creator's storage, cookies or DOM, an inert
//! `document.domain`, and the other sandbox flags are enforced.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn engine() -> Engine {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    e.dialog_policy.confirm = true;
    e.dialog_policy.prompt = Some(String::new());
    e
}

struct Run {
    page: Page,
    navigated: bool,
    windows: usize,
}

fn load(engine: &mut Engine, html: &str) -> Run {
    let url = Url::parse("https://example.test/").unwrap();
    let mut page = engine.load_html(html, url, Viewport { width: 800.0, height: 600.0 });
    let (mut navigated, mut windows) = (false, 0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut quiet = 0;
    while std::time::Instant::now() < deadline && quiet < 5 {
        let busy = page.frames_loading();
        let out = engine.tick(&mut page);
        navigated |= out.navigation.is_some() || engine.take_page_navigation(&mut page).is_some();
        windows += out.new_windows.len();
        std::thread::sleep(std::time::Duration::from_millis(10));
        quiet = if busy { 0 } else { quiet + 1 };
    }
    Run { page, navigated, windows }
}

fn eval(engine: &Engine, page: &mut Page, js: &str) -> String {
    engine.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

/// The parent collects what the framed documents report with postMessage.
const COLLECT: &str = "<script>window.reports = []; addEventListener('message', e => reports.push(e.origin + '=' + e.data));</script>";

fn reports(engine: &Engine, run: &mut Run) -> String {
    eval(engine, &mut run.page, "reports.join('\\n')")
}

#[test]
fn sandboxed_srcdoc_without_same_origin_is_opaque() {
    let mut engine = engine();
    let child = r#"<script>
        const out = [];
        out.push('origin:' + self.origin);
        for (const area of ['localStorage', 'sessionStorage']) {
            try { self[area].getItem('k'); out.push(area + ':allowed'); } catch (e) { out.push(area + ':' + e.name); }
        }
        try { document.cookie = 'a=b'; out.push('cookie:' + document.cookie); } catch (e) { out.push('cookie:' + e.name); }
        try { document.domain = document.domain; out.push('domain:allowed'); } catch (e) { out.push('domain:' + e.name); }
        out.push('domainValue:' + JSON.stringify(document.domain));
        try { indexedDB.open('x'); out.push('idb:allowed'); } catch (e) { out.push('idb:' + e.name); }
        try { parent.document.title; out.push('parentDoc:allowed'); } catch (e) { out.push('parentDoc:' + e.name); }
        parent.postMessage(out.join(','), '*');
    </script>"#;
    let html = format!("{COLLECT}<iframe sandbox=allow-scripts srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
    let mut run = load(&mut engine, &html);
    let got = reports(&engine, &mut run);
    assert_eq!(
        got,
        "null=origin:null,localStorage:SecurityError,sessionStorage:SecurityError,cookie:SecurityError,domain:SecurityError,domainValue:\"\",idb:SecurityError,parentDoc:SecurityError"
    );
    // The creator cannot reach the sandboxed document either.
    let parent_view = eval(&engine, &mut run.page, "(() => { const f = document.querySelector('iframe'); let r = String(f.contentDocument); try { f.contentWindow.document; r += ' reachable'; } catch (e) { r += ' ' + e.name; } return r; })()");
    assert_eq!(parent_view, "null SecurityError");
}

#[test]
fn sandboxed_frame_with_same_origin_keeps_the_creator_origin() {
    let mut engine = engine();
    let child = "<script>try { localStorage.setItem('k', 'v'); } catch (e) {} parent.postMessage(self.origin + ':' + localStorage.getItem('k') + ':' + document.domain, '*');</script>";
    let html = format!("{COLLECT}<iframe sandbox=\"allow-scripts allow-same-origin\" srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
    let mut run = load(&mut engine, &html);
    assert_eq!(reports(&engine, &mut run), "https://example.test=https://example.test:v:example.test");
    let same = eval(&engine, &mut run.page, "String(document.querySelector('iframe').contentDocument !== null)");
    assert_eq!(same, "true");
}

#[test]
fn sibling_sandboxed_frames_do_not_share_an_origin() {
    let mut engine = engine();
    let html = format!(
        "{COLLECT}<iframe name=a sandbox=allow-scripts srcdoc=\"<script>window.secret = 1;</script>\"></iframe>\
         <iframe name=b sandbox=allow-scripts srcdoc=\"<script>try {{ parent.frames.a.secret; parent.postMessage('shared', '*'); }} catch (e) {{ parent.postMessage(e.name, '*'); }}</script>\"></iframe>"
    );
    let mut run = load(&mut engine, &html);
    assert_eq!(reports(&engine, &mut run), "null=SecurityError");
}

#[test]
fn sandbox_without_allow_modals_blocks_dialogs() {
    let mut engine = engine();
    let child = "<script>parent.postMessage('confirm:' + confirm('x') + ',prompt:' + prompt('p', 'd'), '*');</script>";
    for (sandbox, expected) in [("allow-scripts", "confirm:false,prompt:null"), ("allow-scripts allow-modals", "confirm:true,prompt:d")] {
        let html = format!("{COLLECT}<iframe sandbox=\"{sandbox}\" srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
        let mut run = load(&mut engine, &html);
        let got = reports(&engine, &mut run);
        assert!(got.starts_with(&format!("null={expected}")), "{sandbox}: {got}");
    }
}

#[test]
fn sandbox_without_allow_popups_cannot_open_windows() {
    let mut engine = engine();
    engine.aux_windows = false;
    let child = "<script>parent.postMessage(String(window.open('https://other.test/', '_blank')), '*');</script>";
    let html = format!("{COLLECT}<iframe sandbox=allow-scripts srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
    let run = load(&mut engine, &html);
    assert_eq!(run.windows, 0);
    let html = format!("{COLLECT}<iframe sandbox=\"allow-scripts allow-popups\" srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
    let run = load(&mut engine, &html);
    assert_eq!(run.windows, 1);
}

#[test]
fn sandbox_without_allow_top_navigation_cannot_navigate_the_top_page() {
    let mut engine = engine();
    let child = "<script>try { top.location.href = 'https://example.test/elsewhere'; } catch (e) {}</script>";
    let html = format!("<iframe sandbox=allow-scripts srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
    let run = load(&mut engine, &html);
    assert!(!run.navigated);
    let html = format!("<iframe sandbox=\"allow-scripts allow-top-navigation\" srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
    let run = load(&mut engine, &html);
    assert!(run.navigated);
}

#[test]
fn nested_sandboxed_frames_inherit_the_restrictions() {
    let mut engine = engine();
    // The inner frame allows modals and same-origin itself but sits in an
    // outer frame that allows neither, so it stays opaque and modal-less.
    let inner = "<script>var o = []; o.push(self.origin); o.push(String(confirm('x'))); try { localStorage.getItem('k'); o.push('ls'); } catch (e) { o.push(e.name); } parent.parent.postMessage(o.join(','), '*');</script>";
    let outer = format!("<iframe sandbox=\"allow-scripts allow-same-origin allow-modals\" srcdoc=\"{}\"></iframe>", inner.replace('"', "&quot;"));
    let html = format!("{COLLECT}<iframe sandbox=allow-scripts srcdoc=\"{}\"></iframe>", outer.replace('"', "&quot;"));
    let mut run = load(&mut engine, &html);
    assert_eq!(reports(&engine, &mut run), "null=null,false,SecurityError");
}

#[test]
fn popups_from_a_sandboxed_frame_keep_the_sandbox_unless_they_may_escape() {
    let mut engine = engine();
    engine.aux_windows = true;
    let popup = "data:text/html,<script>opener.postMessage(\"confirm:\"+confirm(\"x\"),\"*\")<\\/script>";
    for (sandbox, expected) in [("allow-scripts allow-popups allow-modals", "confirm:true"), ("allow-scripts allow-popups", "confirm:false"), ("allow-scripts allow-popups allow-popups-to-escape-sandbox", "confirm:true")] {
        let child = format!("<script>addEventListener('message', e => parent.postMessage(e.data, '*')); var w = window.open('{popup}'); parent.postMessage('opened:' + !!w, '*');</script>");
        let html = format!("{COLLECT}<iframe sandbox=\"{sandbox}\" srcdoc=\"{}\"></iframe>", child.replace('"', "&quot;"));
        let mut run = load(&mut engine, &html);
        let got = reports(&engine, &mut run);
        for _ in 0..50 { engine.tick(&mut run.page); std::thread::sleep(std::time::Duration::from_millis(20)); }
        let got = reports(&engine, &mut run);
        assert!(got.ends_with(expected), "{sandbox}: {got}");
    }
}
