//! Cascade layers, `@import` conditions, `<style>` load events and the
//! CSSOM of layer / import / scope rules, as scripts see them.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(html: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let page = e.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    (e, page)
}

fn eval(e: &Engine, page: &mut Page, js: &str) -> String {
    e.eval_in_page(page, js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

const COLOR: &str = "getComputedStyle(document.getElementById('t')).color";

#[test]
fn imports_join_layers_and_obey_supports_and_media() {
    // Layer b is declared after a: the import into a loses to b's rule.
    let (e, mut page) = load(
        "<!doctype html><style>@layer a, b; @import url(\"data:text/css,%23t%7Bcolor%3Ared%7D\") layer(a); @layer b { #t { color: green } }</style><p id=t>x</p>",
    );
    assert_eq!(eval(&e, &mut page, COLOR), "rgb(0, 128, 0)");
    // An anonymous import layer sits below an unlayered rule.
    let (e, mut page) = load(
        "<!doctype html><style>@import url(\"data:text/css,%23t%7Bcolor%3Ared%7D\") layer; #t { color: green }</style><p id=t>x</p>",
    );
    assert_eq!(eval(&e, &mut page, COLOR), "rgb(0, 128, 0)");
    // supports() that fails: the sheet is not applied (red would win otherwise).
    let (e, mut page) = load(
        "<!doctype html><style>@import url(\"data:text/css,%23t%7Bcolor%3Ared%7D\") supports(foo: bar); @layer { #t { color: green } }</style><p id=t>x</p>",
    );
    assert_eq!(eval(&e, &mut page, COLOR), "rgb(0, 128, 0)");
    // supports() that holds, with a media condition that holds.
    let (e, mut page) = load(
        "<!doctype html><style>@import url(\"data:text/css,%23t%7Bcolor%3Agreen%7D\") supports(display: block) (min-width: 1px); @layer { #t { color: red } }</style><p id=t>x</p>",
    );
    assert_eq!(eval(&e, &mut page, COLOR), "rgb(0, 128, 0)");
}

#[test]
fn nested_layers_and_properties_follow_the_layer_order() {
    let (e, mut page) = load(
        "<!doctype html><style>@layer { #t { color: green } @layer { #t { color: red } } }</style><p id=t>x</p>",
    );
    assert_eq!(eval(&e, &mut page, COLOR), "rgb(0, 128, 0)");
}

#[test]
fn style_elements_fire_load() {
    let (e, mut page) = load(
        "<!doctype html><script>var log = []; var s = document.createElement('style'); s.onload = function () { log.push('load'); }; \
         s.textContent = '@import url(data:text/css,p%7Bmargin%3A0%7D);'; document.head.appendChild(s);</script><p id=t>x</p>",
    );
    for _ in 0..5 {
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = e.tick(&mut page);
    }
    assert_eq!(eval(&e, &mut page, "log.join(',')"), "load");
}

#[test]
fn cssom_serializes_layer_import_and_scope_rules() {
    let (e, mut page) = load(
        "<!doctype html><style id=s>@layer a, b.c; @import \"data:text/css,\" layer(a.b) supports(display:block) screen; @layer { } @layer d.e { } @scope (.a)to (.b) { }</style>",
    );
    let r = eval(
        &e,
        &mut page,
        "const r = document.getElementById('s').sheet.cssRules; const i = r[1]; \
         [r[0].nameList.join('/'), i.cssText, i.href, i.layerName, i.supportsText, i.media.mediaText, JSON.stringify(r[2].name), r[3].name, r[4].cssText.replace(/\\n/g, '~'), r[4].start, r[4].end].join('|')",
    );
    assert_eq!(
        r,
        "a/b.c|@import url(\"data:text/css,\") layer(a.b) supports(display:block) screen;|data:text/css,|a.b|display:block|screen|\"\"|d.e|@scope (.a) to (.b) {~}|.a|.b"
    );
    // Invalid names and preludes are dropped; imports must lead the sheet.
    let r = eval(
        &e,
        &mut page,
        "const sh = new CSSStyleSheet(); const out = []; \
         for (const t of ['@layer;', '@layer A . A;', '@layer A, B {}', '@layer 123 {}', '@scope () {}', '@scope div {}']) { try { sh.insertRule(t); out.push('ok'); } catch (e) { out.push(e.name); } } \
         const s2 = document.getElementById('s').sheet; \
         try { s2.insertRule('p { color: red }', 0); out.push('ok'); } catch (e) { out.push(e.name); } \
         out.join(',')",
    );
    assert_eq!(r, "SyntaxError,SyntaxError,SyntaxError,SyntaxError,SyntaxError,SyntaxError,HierarchyRequestError");
}

#[test]
fn computed_style_lists_its_properties() {
    let (e, mut page) = load("<!doctype html><p id=t>x</p>");
    let r = eval(
        &e,
        &mut page,
        "const cs = getComputedStyle(document.getElementById('t')); let n = 0, color = false; for (const p of cs) { n++; if (p === 'color') color = cs.getPropertyValue(p) !== ''; } [n === cs.length, n > 200, color, cs.item(0) !== ''].join(',')",
    );
    assert_eq!(r, "true,true,true,true");
}

#[test]
fn implicit_scope_roots_at_the_owner_parent() {
    let (e, mut page) = load(
        "<!doctype html><div><style>@scope { .a { z-index: 1 } }</style><p id=in class=a>x</p></div><p id=out class=a>y</p>",
    );
    assert_eq!(eval(&e, &mut page, "getComputedStyle(document.getElementById('in')).zIndex + '|' + getComputedStyle(document.getElementById('out')).zIndex"), "1|auto");
}

#[test]
fn implicit_scope_in_a_shadow_root_covers_the_shadow_tree() {
    let (e, mut page) = load(
        "<!doctype html><div id=h><template shadowrootmode=open><style>@scope { .a { z-index: 1 } }</style><p class=a id=x>x</p></template></div><p class=a id=out>y</p>",
    );
    assert_eq!(
        eval(&e, &mut page, "getComputedStyle(document.getElementById('h').shadowRoot.getElementById('x')).zIndex + '|' + getComputedStyle(document.getElementById('out')).zIndex"),
        "1|auto"
    );
}
