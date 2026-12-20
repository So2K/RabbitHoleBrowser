//! CSSOM behaviour of the `background` family and `box-shadow`: parsing
//! validity, canonical serialization, shorthand expansion and the computed
//! value lists (CSS Backgrounds 3 §2 and §7, CSSOM §6.7).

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

/// Runs the checks in `body` (which call `valid`, `invalid`, `computed`,
/// `eq`) and returns the failures, one per line.
fn run(body: &str) -> String {
    let (e, mut page) = load(
        "<!doctype html><style>#t { background-image: none, none, none; font-size: 40px }</style><div id=t></div><div id=u></div>",
    );
    let js = format!(
        r#"(function() {{
        const fails = [];
        const d = document.getElementById('u');
        const t = document.getElementById('t');
        function set(el, p, v) {{ el.style[p] = ''; el.style[p] = v; return el.style[p]; }}
        function valid(p, v, expected) {{
            const got = set(d, p, v);
            const ok = Array.isArray(expected) ? expected.includes(got) : got === (expected === undefined ? v : expected);
            if (!ok) fails.push('valid ' + p + ' = ' + v + ' -> [' + got + '] expected ' + JSON.stringify(expected === undefined ? v : expected));
            else {{ d.style[p] = got; if (d.style[p] !== got) fails.push('roundtrip ' + p + ' = ' + v + ' -> [' + d.style[p] + '] from [' + got + ']'); }}
        }}
        function invalid(p, v) {{
            const got = set(d, p, v);
            if (got !== '') fails.push('invalid ' + p + ' = ' + v + ' -> [' + got + ']');
        }}
        function computed(p, v, expected) {{
            t.style[p] = ''; t.style[p] = v;
            const got = getComputedStyle(t)[p];
            const want = expected === undefined ? v : expected;
            if (got !== want) fails.push('computed ' + p + ' = ' + v + ' -> [' + got + '] expected [' + want + ']');
            t.style[p] = '';
        }}
        function eq(what, got, want) {{ if (got !== want) fails.push(what + ' -> [' + got + '] expected [' + want + ']'); }}
        {body}
        return fails.join('\n');
    }})()"#
    );
    eval(&e, &mut page, &js).replace("\\n", "\n")
}

#[test]
fn box_shadow_validity_and_serialization() {
    let out = run(r#"
        valid('box-shadow', 'none');
        valid('box-shadow', '1px 2px');
        valid('box-shadow', 'red 1px 2px 3px -4px inset');
        valid('box-shadow', 'inset 1px 2px red', 'red 1px 2px inset');
        valid('box-shadow', '1px -2px inset, red -3px 4px');
        valid('box-shadow', 'inset 1px -2px, -3px 4px red', '1px -2px inset, red -3px 4px');
        valid('box-shadow', '-4px 4px 0 green', 'green -4px 4px 0px');
        valid('box-shadow', 'inset green 4px -4px 0 0', 'green 4px -4px 0px 0px inset');
        valid('box-shadow', '4px -4px inset green', 'green 4px -4px inset');
        valid('box-shadow', '1px 1px calc(-1px)');
        valid('box-shadow', '1px 1px calc(1em - 2px)');
        for (const v of ['auto', '1 2', '1% 2%', '1px calc(2px + 2%)', '1px', '1px 2px 3px 4px 5px', 'red 1px 2px blue', 'red', '4px red',
            'red 4px', '-4px red 4px', 'red -4px 4px red', '-4px 4px red 0', '-4px 4px 0 red 0', 'inset', 'inset 4px', '4px inset',
            '4px inset -4px', 'inset 4px -4px inset', '4px -4px inset 0', '4px -4px 0 inset 0', 'red inset', 'inset red', '4px red inset',
            'red inset 4px', '4px inset red', 'inset red 4px', '4px red inset -4px', '4px red 4px inset', '4px -4px red inset 0',
            '4px -4px inset 0 red', '1px 1px -1px']) invalid('box-shadow', v);
    "#);
    assert_eq!(out, "");
}

#[test]
fn background_longhand_validity_and_serialization() {
    let out = run(r#"
        valid('background-attachment', 'scroll, fixed, local, fixed, scroll');
        for (const v of ['auto', 'local, none']) invalid('background-attachment', v);
        valid('background-clip', 'border-area text');
        valid('background-clip', 'text border-area', 'border-area text');
        valid('background-clip', 'border-area text, content-box');
        for (const v of ['fill-box', 'margin-box', 'stroke-box', 'view-box', 'border']) { invalid('background-clip', v); }
        for (const v of ['fill-box', 'margin-box', 'stroke-box', 'view-box']) invalid('background-origin', v);
        valid('background-size', '1px', '1px auto');
        valid('background-size', 'auto auto', 'auto');
        valid('background-size', 'auto 1px, 2% 3%, contain');
        for (const v of ['-1px', '2% -3%', '1px 2px 3px']) invalid('background-size', v);
        valid('background-repeat', 'repeat repeat', ['repeat', 'repeat repeat']);
        valid('background-repeat', 'repeat space, round no-repeat, repeat-x');
        for (const v of ['repeat repeat-x', 'repeat-y round', 'repeat space round']) invalid('background-repeat', v);
        valid('background-image', 'none, url("http://www.example.com/")', ['none, url("http://www.example.com/")', 'none, url(http://www.example.com/)']);
        for (const v of ['none, auto', 'radial-gradient(circle -10px at center, red, blue)', 'cross-fade(auto blue, 50% red)', 'cross-fade(101% red, green)',
            'light-dark("light.png", "dark.png")']) invalid('background-image', v);
        valid('background-image', 'cross-fade( 1% red, green)', 'cross-fade(red 1%, green)');
        valid('background-image', 'cross-fade(red 1%, cross-fade(red 2%, green))');
        valid('background-image', 'cross-fade(50% url(http://www.example.com), 50% url(http://www.example.com))',
            ['cross-fade(url(http://www.example.com) 50%, url(http://www.example.com) 50%)', 'cross-fade(url("http://www.example.com") 50%, url("http://www.example.com") 50%)']);
        valid('background-position', 'center left', ['left center', 'left']);
        valid('background-position', 'center right 7%', 'right 7% center');
        valid('background-position', 'bottom 16% left', ['left bottom 16%', 'left 0% bottom 16%']);
        valid('background-position', 'top 17px right 18px', 'right 18px top 17px');
        valid('background-position', 'top left', 'left top');
        valid('background-position', 'left 10px center', ['left 10px center', '10px']);
        for (const v of ['left right', 'top bottom', '1% center 2px', 'right 7% 50%', '50% top 8px', 'left 10px 50%', '100% top 14%', '0% bottom 16%']) invalid('background-position', v);
        valid('background-position-x', 'calc(10px - 0.5em), left -20%, right 10px', 'calc(-0.5em + 10px), left -20%, right 10px');
        for (const v of ['top', 'bottom', 'center 10px', '20% left', 'right left', 'left, center right']) invalid('background-position-x', v);
    "#);
    assert_eq!(out, "");
}

#[test]
fn background_shorthand_expands_and_serializes() {
    let out = run(r#"
        function sh(value, longhands) {
            d.style.cssText = '';
            d.style.background = value;
            for (const [k, v] of Object.entries(longhands)) {
                const got = d.style.getPropertyValue(k);
                if (got !== v) fails.push('shorthand ' + value + ': ' + k + ' [' + got + '] expected [' + v + ']');
            }
        }
        sh('none', {'background-image': 'none', 'background-position': '0% 0%', 'background-size': 'auto', 'background-repeat': 'repeat',
            'background-attachment': 'scroll', 'background-origin': 'padding-box', 'background-clip': 'border-box', 'background-color': 'transparent'});
        sh('url("https://example.com/") 1px 2px / 3px 4px space round local padding-box content-box, rgb(5, 6, 7) url("https://example.com/") 1px 2px / 3px 4px space round local padding-box content-box',
            {'background-image': 'url("https://example.com/"), url("https://example.com/")', 'background-position': '1px 2px, 1px 2px',
             'background-size': '3px 4px, 3px 4px', 'background-repeat': 'space round, space round', 'background-attachment': 'local, local',
             'background-origin': 'padding-box, padding-box', 'background-clip': 'content-box, content-box', 'background-color': 'rgb(5, 6, 7)'});
        sh('border-box content-box', {'background-origin': 'border-box', 'background-clip': 'content-box'});
        sh('border-area', {'background-origin': 'border-box', 'background-clip': 'border-area'});
        sh('border-area text', {'background-origin': 'border-box', 'background-clip': 'border-area text'});
        const cases = [
            ['yellow', 'yellow'],
            ['no-repeat url(/favicon.ico)', 'url("/favicon.ico") no-repeat'],
            ['url(/favicon.ico) no-repeat, url(/favicon.ico) no-repeat', 'url("/favicon.ico") no-repeat, url("/favicon.ico") no-repeat'],
            ['url("/favicon.ico") 0% 0% / 10rem', 'url("/favicon.ico") 0% 0% / 10rem auto'],
            ['url(/favicon.ico) top left no-repeat, url(/favicon.ico) center / 100% 100% no-repeat, url(/favicon.ico) white',
             'url("/favicon.ico") left top no-repeat, url("/favicon.ico") center center / 100% 100% no-repeat, url("/favicon.ico") white'],
            ['padding-box border-box', 'none'], ['0% 0%', 'none'], ['0% 0% / auto', 'none'], ['repeat', 'none'], ['scroll', 'none'],
            ['transparent', 'none'], ['repeat red', 'red'], ['scroll url(/favicon.ico)', 'url("/favicon.ico")'],
        ];
        for (const [input, want] of cases) {
            d.style.cssText = '';
            d.style.background = input;
            eq('background: ' + input, d.style.background, want);
            const again = d.style.background;
            d.style.cssText = '';
            d.style.background = again;
            eq('round trip ' + input, d.style.background, again);
        }
        // An offset from an edge is anchored on the other axis too.
        for (const [declarations, want] of [
            ['background: none; background-position-x: right 10px', 'right 10px top 0%'],
            ['background: none; background-position-y: bottom 20px', 'left 0% bottom 20px'],
            ['background: none; background-size: contain', '0% 0% / contain'],
        ]) {
            d.style.cssText = declarations;
            const value = d.style.background;
            eq(declarations, value, want);
            d.style.cssText = '';
            d.style.background = value;
            eq('round trip ' + declarations, d.style.background, value);
        }
        invalid('background', 'red, green');
        invalid('background', 'black 0 url(https://example.invalid/) / cover');
        d.style.cssText = 'background: inherit';
        eq('inherit', d.style.background, 'inherit');
        eq('inherit text', d.style.cssText, 'background: inherit;');
        d.style.cssText = 'background: inherit; background-color: red';
        eq('inherit then color', d.style.backgroundColor, 'red');
        eq('inherit then color shorthand', d.style.background, '');
        d.style.cssText = 'background: red; background-clip: border-box;';
        eq('clip initial', d.style.cssText, 'background: red;');
        d.style.cssText = 'background: red; background-clip: content-box;';
        eq('clip content', d.style.cssText, 'background: padding-box content-box red;');
        d.style.cssText = 'background: content-box red; background-clip: padding-box;';
        eq('clip one box', d.style.cssText, 'background: content-box padding-box red;');
        d.style.cssText = 'background: border-box content-box red; background-clip: padding-box;';
        eq('clip two boxes', d.style.cssText, 'background: border-box padding-box red;');
    "#);
    assert_eq!(out, "");
}

#[test]
fn background_computed_lists_keep_their_own_length() {
    let out = run(r#"
        computed('background-attachment', 'local');
        computed('background-attachment', 'scroll, fixed, local');
        computed('background-attachment', 'scroll');
        computed('background-clip', 'content-box, border-box');
        computed('background-clip', 'border-area text, content-box');
        computed('background-clip', 'text border-area', 'border-area text');
        computed('background-origin', 'border-box, padding-box, content-box');
        computed('background-origin', 'border-box');
        computed('background-repeat', 'repeat-x, repeat');
        computed('background-repeat', 'repeat repeat', 'repeat');
        computed('background-repeat', 'repeat space, round no-repeat, repeat-x');
        computed('background-size', 'auto auto', 'auto');
        computed('background-size', 'auto, 100%', 'auto, 100% auto');
        computed('background-size', 'auto 1px, 2% 3%, contain');
        computed('background-position', 'left 10px center', '10px 50%');
        computed('background-position', 'bottom 16% left', '0% 84%');
        computed('background-position', 'top 17px right -18px', 'calc(100% + 18px) 17px');
        computed('background-position', 'center, left, bottom', '50% 50%, 0% 50%, 50% 100%');
        computed('background-position-x', 'center, left, right', '50%, 0%, 100%');
        computed('background-position-y', 'calc(10px - 0.5em), top -20%, bottom 10px', '-10px, -20%, calc(100% - 10px)');
        t.style.background = 'border-area text';
        eq('shorthand clip', getComputedStyle(t).backgroundClip, 'border-area text');
        t.style.background = 'content-box';
        eq('shorthand origin', getComputedStyle(t).backgroundOrigin, 'content-box');
    "#);
    assert_eq!(out, "");
}

#[test]
fn border_shorthands_drop_invalid_values() {
    let out = run(r#"
        for (const v of ['auto', 'thin double green 1px', '-2em', '2px solid color-mix(42deg)', '2px solid color-contrast(42deg)']) invalid('border', v);
        for (const v of ['none', 'thin medium thick medium thin', '-1px']) invalid('border-width', v);
        for (const v of ['auto', 'black, white', 'black white red green blue']) invalid('border-color', v);
        for (const v of ['auto', 'solid double groove ridge none']) invalid('border-style', v);
        valid('border-color', 'currentColor', 'currentcolor');
        valid('border-color', 'red yellow green blue');
        valid('border', '5px dotted blue');
        valid('border-top', 'thin');
        d.style.cssText = '';
        d.style.border = '5px dotted blue';
        eq('border-image-source', d.style.borderImageSource, 'none');
        eq('border-image-slice', d.style.borderImageSlice, '100%');
        eq('border-image-width', d.style.borderImageWidth, '1');
        eq('border-image-outset', d.style.borderImageOutset, '0');
        eq('border-image-repeat', d.style.borderImageRepeat, 'stretch');
        eq('border-image', d.style.borderImage, 'none');
        eq('border cssText', d.style.cssText, 'border: 5px dotted blue;');
        d.style.cssText = '';
        d.style.webkitBorderRadius = '1px 2px';
        eq('webkit radius', d.style.borderRadius, '1px 2px');
        d.style.cssText = '';
        d.style.borderRadius = '1px 2px';
        eq('webkit radius read', d.style.webkitBorderRadius, '1px 2px');
    "#);
    assert_eq!(out, "");
}
