//! CSSOM View geometry from the live range's actual layout fragments.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

fn check(html: &str, body: &str) -> String {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let mut page = e.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    let js = format!("(() => {{ const r = document.createRange(), t = document.getElementById('t'); {body} }})()");
    e.eval_in_page(&mut page, &js).trim_matches(|c| c == '\'' || c == '"').to_string()
}

#[test]
fn range_measures_text_offsets_in_transformed_blocks_and_vertical_lines() {
    for mode in ["horizontal-tb", "vertical-rl", "vertical-lr"] {
        let html = format!(r#"<!doctype html><style>
            #t {{ writing-mode: {mode}; width: 250px; height: 250px; padding: 10px;
                 font: 20px/48px monospace; letter-spacing: 3px; transform-origin: 0 0; transform: scale(2) }}
        </style><div id=t>MMMM</div>"#);
        let got = check(&html, r#"
            const n = t.firstChild, vert = getComputedStyle(t).writingMode !== 'horizontal-tb';
            function bounds(a, b) {
                r.setStart(n, a); r.setEnd(n, b);
                const q = r.getBoundingClientRect();
                return vert ? [q.top,q.height,q.width] : [q.left,q.width,q.height];
            }
            // Four letters and three gaps (3px each at 2x scale).
            const all = bounds(0,4), first = bounds(0,1), next = bounds(1,2), caret = bounds(2,2);
            return [first[1] > 15, first[1] < 60, Math.abs(all[1] - (first[1]*4 - 6)) < 1,
                    Math.abs(next[0] - first[0] - first[1]) < 1,
                    Math.abs(caret[0] - next[0] - next[1]) < 1, caret[1], caret[2] > 0].join('/');
        "#);
        assert_eq!(got, "true/true/true/true/true/0/true", "{mode}");
    }
}

#[test]
fn range_keeps_lines_separate_includes_partial_graphemes_and_excludes_detached_text() {
    let got = check("<!doctype html><pre id=t>M😀e\u{301}A\nMM</pre>", r#"
        const n = t.firstChild;
        function box(a, b) { r.setStart(n,a); r.setEnd(n,b); return r.getBoundingClientRect(); }
        const all = box(0,n.length), lines = r.getClientRects();
        const emoji = box(1,3), low = box(2,3), accented = box(3,5), accent = box(4,5);
        const snapshot = box(0,1);
        t.remove();
        return [lines.length, lines[0].top < lines[lines.length-1].top, all.height > lines[0].height,
                emoji.width > 0 && emoji.left === low.left && emoji.width === low.width,
                accent.width > 0 && accent.left === accented.left && accent.width === accented.width,
                snapshot.width > 0, r.getClientRects().length, r.getBoundingClientRect().width].join('/');
    "#);
    assert_eq!(got, "2/true/true/true/true/true/0/0");
}

#[test]
fn range_reports_outer_selected_element_and_nested_text_in_content_order() {
    let got = check("<!doctype html><div id=t><div style='padding:8px'><b>abc</b></div></div>", r#"
        r.selectNodeContents(t);
        const a = r.getClientRects();
        const result = [a.length, a[0].width > a[a.length-1].width];
        r.collapse(true);
        result.push(r.getClientRects().length, r.getBoundingClientRect().height);
        return result.join('/');
    "#);
    assert_eq!(got, "2/true/0/0");
}

#[test]
fn svg_text_range_uses_the_screen_transform_and_utf16_offsets() {
    let got = check(r#"<!doctype html><svg width="300" height="100">
      <text x="15" y="25" id="t" transform="scale(2 1)">M😀MM</text></svg>"#, r#"
        const n = t.firstChild;
        function box(a, b) { r.setStart(n, a); r.setEnd(n, b); return r.getBoundingClientRect(); }
        const all = box(0, n.length), first = box(0,1), emoji = box(1,3), low = box(2,3);
        return [all.width > 0, Math.abs(t.getBoundingClientRect().width - all.width) < 1,
                first.width > 0 && first.width < all.width,
                Math.abs(first.right - emoji.left) < 1, emoji.width === low.width].join('/');
    "#);
    assert_eq!(got, "true/true/true/true/true");
}
