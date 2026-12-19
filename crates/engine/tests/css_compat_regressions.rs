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

#[test]
fn pseudo_element_box_quads_cover_generated_boxes() {
    let (e, mut page) = load(
        "<!doctype html><style>#h { position: absolute; left: 100px; top: 50px; } #h::before { content: 'b'; display: inline-block; width: 48px; height: 20px; } #h::after { content: 'a'; position: absolute; right: -18px; top: 0; width: 10px; height: 10px; }</style><button id=h>x</button>",
    );
    let js = "const h = document.getElementById('h'); ['::before', '::after'].map(t => { const q = h.pseudo(t).getBoxQuads()[0].getBounds(); return t + ':' + (q.width > 0 && q.height > 0); }).join(' ')";
    assert_eq!(eval(&e, &mut page, js), "::before:true ::after:true");
}

#[test]
fn text_decoration_thickness_percent_is_computed_as_a_percentage() {
    let (e, mut page) = load("<!doctype html><div id=d style='text-decoration-thickness: 10%'></div>");
    let js = "const m = document.getElementById('d').computedStyleMap().get('text-decoration-thickness'); getComputedStyle(document.getElementById('d')).textDecorationThickness + ' ' + m.unit";
    assert_eq!(eval(&e, &mut page, js), "10% percent");
}

#[test]
fn text_emphasis_position_rejects_numeric_typed_values() {
    let (e, mut page) = load("<!doctype html><div id=d></div>");
    let js = "const d = document.getElementById('d'); let threw = false; try { d.attributeStyleMap.set('text-emphasis-position', CSS.px(3)); } catch (x) { threw = x instanceof TypeError; } String(threw)";
    assert_eq!(eval(&e, &mut page, js), "true");
}

#[test]
fn logical_properties_test_prefixed_horizontal_bt() {
    let (e, mut page) = load("<!doctype html><div id=d></div>");
    assert_eq!(eval(&e, &mut page, "String(CSS.supports('-webkit-writing-mode', 'horizontal-bt'))"), "true");
}

#[test]
fn outline_offset_computes_snapped() {
    let (e, mut page) = load("<!doctype html><div id=d style='outline: solid 0.5px blue; outline-offset: 0.5px'></div>");
    let js = "const s = getComputedStyle(document.getElementById('d')); s.outlineOffset + ' ' + s.outlineWidth";
    assert_eq!(eval(&e, &mut page, js), "1px 1px");
}

#[test]
fn z_index_preserves_large_integers_through_serialization() {
    let (e, mut page) = load("<!doctype html><div id=t></div>");
    let js = r#"
        const t = document.getElementById('t');
        t.style.cssText = 'z-index: 2147483644;';
        const results = [t.style.cssText, getComputedStyle(t).zIndex];
        t.style.zIndex = '-2147483645';
        results.push(t.style.zIndex, getComputedStyle(t).zIndex);
        t.style.setProperty('--level', '2147483645');
        t.style.zIndex = 'var(--level)';
        results.push(t.style.getPropertyValue('--level'), getComputedStyle(t).zIndex);
        t.style.zIndex = 'calc(2147483644 + 1)';
        results.push(t.style.zIndex, getComputedStyle(t).zIndex);
        results.join('|')
    "#;
    assert_eq!(
        eval(&e, &mut page, js),
        "z-index: 2147483644;|2147483644|-2147483645|-2147483645|2147483645|2147483645|calc(2147483645)|2147483645",
    );
}
