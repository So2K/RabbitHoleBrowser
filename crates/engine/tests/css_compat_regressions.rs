//! Regressions found by the merged compat run: empty function results,
//! `white-space-collapse` keywords, `block math` in Typed OM and
//! `named-feature()`.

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

#[test]
fn empty_function_result_equals_an_empty_custom_property() {
    let (e, mut page) = load(
        "<!doctype html><style>@function --f() { result:; } #t { --actual: --f(); --expected:; }</style><div id=t></div>",
    );
    let js = "const c = getComputedStyle(document.getElementById('t')); String(c.getPropertyValue('--actual') === c.getPropertyValue('--expected'))";
    assert_eq!(eval(&e, &mut page, js), "true");
}

#[test]
fn white_space_collapse_accepts_discard_and_preserve_spaces() {
    let (e, mut page) = load("<!doctype html><div id=d></div>");
    let js = "const d = document.getElementById('d'); ['discard', 'preserve-spaces'].map(k => { d.style.whiteSpaceCollapse = ''; d.attributeStyleMap.set('white-space-collapse', new CSSKeywordValue(k)); const r = d.attributeStyleMap.get('white-space-collapse'); return d.style.whiteSpaceCollapse + '/' + r.value; }).join(' ')";
    assert_eq!(eval(&e, &mut page, js), "discard/discard preserve-spaces/preserve-spaces");
}

#[test]
fn block_math_is_not_a_keyword_in_typed_om() {
    let (e, mut page) = load("<!doctype html><div id=d></div>");
    let js = "const d = document.getElementById('d'); d.style.display = 'block math'; const r = d.attributeStyleMap.get('display'); Object.prototype.toString.call(r) + ' ' + getComputedStyle(d).display";
    assert_eq!(eval(&e, &mut page, js), "[object CSSStyleValue] block");
}

#[test]
fn supports_named_feature() {
    let (e, mut page) = load("<!doctype html><div id=d></div>");
    let js = "[CSS.supports('named-feature(anchor-position-follows-transforms)'), CSS.supports('named-feature(unknown-feature)')].join(' ')";
    assert_eq!(eval(&e, &mut page, js), "true false");
}

#[test]
fn inline_style_display_keeps_layout_function() {
    let (e, mut page) = load("<!doctype html><div id=d></div>");
    let js = "const d = document.getElementById('d'); const out = []; for (const v of ['layout(test1)', 'layout()', 'layout(a, b)']) { d.style.display = ''; d.style.display = v; out.push(d.style.display); } out.join('|')";
    assert_eq!(eval(&e, &mut page, js), "layout(test1)||");
}
