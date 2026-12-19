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
fn sheet_selector_class_prefix_observes_whole_dash_runs_and_mutations() {
    let (e, mut page) = load(r#"<!doctype html>
        <style>
          #box { color: red }
          #box:has(> .icon-*) { color: green }
          #box:has(> .icon--*) { color: blue }
        </style>
        <div id="box"><i></i></div>"#);
    let got = eval(&e, &mut page, r#"(() => {
        const box = document.getElementById('box'), i = box.firstElementChild, result = [];
        for (const value of ['icon-', 'other icon-a', 'icon--a', 'icon---a', 'icon-a-b']) {
            i.className = value;
            result.push(i.matches('.icon-*'), getComputedStyle(box).color);
        }
        result.push(CSS.supports('selector(:is(:has(:unknown, b), div))'));
        result.push(box.matches(':is(:has(:unknown, b), div)'));
        return result.join('/');
    })()"#);
    assert_eq!(got, "false/rgb(255, 0, 0)/true/rgb(0, 128, 0)/false/rgb(0, 0, 255)/false/rgb(255, 0, 0)/true/rgb(0, 128, 0)/false/true");
}

#[test]
fn sheet_selector_has_rejects_bad_arguments_but_keeps_forgiving_lists_inside() {
    let (e, mut page) = load("<!doctype html><div><b></b></div>");
    let got = eval(&e, &mut page, r#"(() => {
        const d = document.querySelector('div');
        const sheet = new CSSStyleSheet();
        const invalid = ['', 'b,', 'b, 42', ', b', 'b, :unsupported', '> ', ':not(:has(b))',
            ':has(b)', 'b:before', 'b::before', '::part(item)', 'b::slotted(i)'];
        const result = invalid.map(value => {
            const selector = 'div:has(' + value + ')';
            sheet.replaceSync(selector + ' {}');
            try { d.matches(selector); return 'parsed'; }
            catch (e) { return e.name === 'SyntaxError' && sheet.cssRules.length === 0 ? '' : 'wrong error ' + value; }
        });
        return [result.filter(Boolean).join(','), d.matches(':has(:is(:has(b), b))'),
                d.matches(':has(:where(::before, i))'), d.matches(':is(:has(, b), div)')].join('/');
    })()"#);
    assert_eq!(got, "/true/false/true");
}

#[test]
fn sheet_selector_matches_each_relative_combinator_from_the_subject() {
    let (e, mut page) = load(r#"<!doctype html><main>
        <section><i id="label"></i></section>
        <aside><div><b></b></div></aside>
        <nav><span></span></nav>
    </main>
    <style>
        section:has(+ aside .active) #label { color: green }
        section:has(~ nav > .active) #label { color: blue }
    </style>"#);
    let got = eval(&e, &mut page, r#"(() => {
        const match = s => document.querySelector('section').matches(':has(' + s + ')');
        const b = document.querySelector('b'), span = document.querySelector('span');
        const label = document.getElementById('label');
        const color = () => getComputedStyle(label).color;
        const results = ['+ aside div > b', '+ aside + nav > span', '~ nav span', '> i',
            '+ nav span', '+ aside > b', 'section i', 'main i', '> i + aside'].map(match);
        b.className = 'active';
        results.push(color());
        span.className = 'active';
        results.push(color());
        span.remove();
        results.push(color());
        b.className = '';
        results.push(color());
        return results.join('/');
    })()"#);
    assert_eq!(got, "true/true/true/true/false/false/false/false/false/rgb(0, 128, 0)/rgb(0, 0, 255)/rgb(0, 128, 0)/rgb(0, 0, 0)");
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

#[test]
fn integer_cssom_rejects_non_integer_tokens_before_canonicalization() {
    let (e, mut page) = load("<!doctype html><style>#t { z-index: 4; z-index: 1e1 }</style><div id=t></div>");
    let js = r#"
        const t = document.getElementById('t');
        const errors = [];
        if (getComputedStyle(t).zIndex !== "4") errors.push('sheet');
        for (const prop of ['z-index', 'order', 'column-count', 'widows', 'orphans']) {
            t.style.setProperty(prop, '7', 'important');
            for (const invalid of ['1e1', '1.1E+1', '10.0', '10.1', '10px', 'none', 'auto 1']) {
                if (CSS.supports(prop, invalid)) errors.push(prop + ' supports ' + invalid);
                t.style.setProperty(prop, invalid);
                if (t.style.getPropertyValue(prop) !== '7' || !t.style.getPropertyPriority(prop))
                    errors.push(prop + ' replaced by ' + invalid);
            }
            t.style.setProperty(prop, 'calc(1.1e1 + 0.5)');
            if (getComputedStyle(t).getPropertyValue(prop) !== '12') errors.push(prop + ' calc');
        }
        t.style.cssText = 'z-index: 9; z-index: 1.0; order: -7; order: 1e0;';
        if (t.style.zIndex !== '9' || t.style.order !== '-7') errors.push('cssText');
        errors.join('|')
    "#;
    assert_eq!(eval(&e, &mut page, js), "");
}

#[test]
fn integer_cssom_preserves_number_type_through_substitutions() {
    let (e, mut page) = load("<!doctype html><div id=t></div>");
    let js = r#"
        const t = document.getElementById('t');
        const read = () => getComputedStyle(t).zIndex;
        t.style.cssText = '--n: 1e1; z-index: var(--n)';
        const result = [read()];
        t.style.zIndex = 'calc(var(--n))';
        result.push(read());
        t.style.zIndex = 'var(--missing, 1.0)';
        result.push(read());
        t.style.setProperty('--n', '-7');
        t.style.zIndex = 'var(--n)';
        result.push(read());
        t.style.zIndex = 'calc(-1.5)';
        result.push(read());
        result.join('|')
    "#;
    assert_eq!(eval(&e, &mut page, js), "auto|10|auto|-7|-1");
}

#[test]
fn integer_cssom_uses_property_grammar_and_preserves_pending_values() {
    let (e, mut page) = load("<!doctype html><div id=t></div>");
    let js = r#"
        const t = document.getElementById('t');
        t.style.initialLetter = '1.1 1e1';
        t.style.animationTimingFunction = 'steps(calc(0/0), jump-none)';
        t.style.zIndex = 'random(--limit, 25, 50)';
        const result = [t.style.initialLetter, t.style.animationTimingFunction, t.style.zIndex];
        t.style.initialLetter = '1.1 calc(10.1)';
        result.push(getComputedStyle(t).initialLetter);
        t.style.animationTimingFunction = 'steps(calc(1), jump-none)';
        result.push(getComputedStyle(t).animationTimingFunction);
        t.style.zIndex = 'sibling-index()';
        result.push(getComputedStyle(t).zIndex);
        result.join('|')
    "#;
    assert_eq!(eval(&e, &mut page, js), "||random(--limit, 25, 50)|1.1 10|steps(2, jump-none)|1");
}

#[test]
fn counter_cssom_keeps_defaults_escaped_names_and_calculations() {
    let (e, mut page) = load("<!doctype html><div id=t></div>");
    let js = r#"
        const s = document.getElementById('t').style;
        s.counterIncrement = 'chapter section -3';
        s.counterReset = 'chapter reversed(sec) page calc(-2.5)';
        s.counterSet = 'a\\ 8 9 b';
        s.counterIncrement = 'none item';
        [s.counterIncrement, s.counterReset, s.counterSet].join('|')
    "#;
    assert_eq!(eval(&e, &mut page, js), "chapter 1 section -3|chapter 0 reversed(sec) page calc(-2.5)|a\\ 8 9 b 0");
}

#[test]
fn stylesheet_integer_declarations_use_the_same_validation_as_inline_style() {
    let (e, mut page) = load("<!doctype html><style>#t { z-index: 4; order: 2 }</style><div id=t></div>");
    let js = r#"
        const s = document.styleSheets[0].cssRules[0].style;
        const t = document.getElementById('t');
        s.zIndex = '1e1';
        s.setProperty('order', 'none');
        const result = [s.zIndex, s.order, getComputedStyle(t).zIndex];
        s.cssText = 'z-index: 7; z-index: 3px; orphans: 3; orphans: 1e1; counter-reset: item;';
        result.push(s.zIndex, s.orphans, s.counterReset);
        s.zIndex = 'calc(1.0e1 + 0.5)';
        result.push(getComputedStyle(t).zIndex);
        result.join('|')
    "#;
    assert_eq!(eval(&e, &mut page, js), "4|2|4|7|3|item 0|11");
}

#[test]
fn sheet_selector_filters_invalid_lists_in_source_and_nested_groups() {
    let (e, mut page) = load(r#"<style id="s">
        [a='x' i i] { color: red }
        .good, :nth-child(n-b1) { width: 7px }
        [a='x'i] { color: green }
        @media all { [a i=x] {} :nth-of-type(2n + 1) {} }
    </style><div class=good a=X></div>"#);
    let got = eval(&e, &mut page, r#"(() => {
        const list = document.getElementById('s').sheet.cssRules;
        const el = document.querySelector('.good');
        return [list.length, list[1].cssRules?.length, getComputedStyle(el).color].join('/');
    })()"#);
    assert_eq!(got, "2/1/rgb(0, 128, 0)");
}

#[test]
fn sheet_selector_replacement_and_insertion_use_the_same_namespace_and_forgiving_lists() {
    let (e, mut page) = load("<body></body>");
    let got = eval(&e, &mut page, r#"(() => {
        const sheet = new CSSStyleSheet();
        sheet.replaceSync('@namespace t "urn:test"; t|p {} z|x {} :is(.a, [a=x q]) {} :nth-last-child(+ n + 4) {}');
        const result = [sheet.cssRules.length];
        for (const selector of ['t|p', 'z|p', ':is(.a,[a=x q])', ':nth-last-child(+ n + 4)']) {
            try { sheet.insertRule(selector + ' {}', sheet.cssRules.length); result.push('ok'); }
            catch(e) { result.push(e.name); }
        }
        return result.join('/');
    })()"#);
    assert_eq!(got, "3/ok/SyntaxError/ok/SyntaxError");
}
