//! Text outlines retain their own computed width and color across inline
//! inheritance, zoom and changes to individual shorthand components.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn page(css: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let html = format!("<!doctype html><style>body{{margin:10px;font:48px/1.5 sans-serif}}{css}</style><div><span id=t>MW</span></div>");
    let p = e.load_html(&html, Url::parse("about:blank").unwrap(), Viewport { width: 400.0, height: 250.0 });
    (e, p)
}

fn eval(e: &mut Engine, p: &mut Page, js: &str) -> String {
    e.eval_in_page(p, js).trim_matches(|c| c == '"' || c == '\'').to_string()
}

#[test]
fn webkit_text_stroke_shorthand_and_longhands_are_consistent() {
    let (mut e, mut p) = page("span{color:lime}");
    assert_eq!(eval(&mut e, &mut p, "var t=document.getElementById('t'), s=t.style,
        k='-webkit-text-stroke', w=k+'-width', c=k+'-color', css=()=>getComputedStyle(t).getPropertyValue(k);
        s.setProperty(k,'red thin');[s.getPropertyValue(k),s.getPropertyValue(w),s.getPropertyValue(c),css()].join('/')"),
        "thin red/thin/red/1px rgb(255, 0, 0)");
    assert_eq!(eval(&mut e, &mut p, "s.setProperty(w,'0.5px');css()"), "0.5px rgb(255, 0, 0)");
    assert_eq!(eval(&mut e, &mut p, "s.setProperty(k,'medium');css()"), "3px rgb(0, 255, 0)");
    assert_eq!(eval(&mut e, &mut p, "s.setProperty(k,'blue');css()"), "0px rgb(0, 0, 255)");
    assert_eq!(eval(&mut e, &mut p, "s.removeProperty(k);css()"), "0px rgb(0, 255, 0)");
}

#[test]
fn rule_text_stroke_uses_the_same_shorthand_and_cascade_as_inline_styles() {
    let (mut e, mut p) = page("span{-webkit-text-stroke:lime 2px; -webkit-text-stroke:3px 4px}");
    assert_eq!(eval(&mut e, &mut p, "var rule=document.styleSheets[0].cssRules[1], s=rule.style,
        t=document.getElementById('t'), k='-webkit-text-stroke', w=k+'-width', c=k+'-color';
        [s.getPropertyValue(k),s.getPropertyValue(w),s.getPropertyValue(c),getComputedStyle(t).getPropertyValue(k)].join('/')"),
        "2px lime/2px/lime/2px rgb(0, 255, 0)");
    assert_eq!(eval(&mut e, &mut p, "s.setProperty(k,'4px red');s.setProperty(w,'0.5em');
        getComputedStyle(t).getPropertyValue(k)"), "24px rgb(255, 0, 0)");
}

#[test]
fn stroke_grammar_rejects_duplicate_and_invalid_values_atomically() {
    let (mut e, mut p) = page("");
    assert_eq!(eval(&mut e, &mut p, "var t=document.getElementById('t'), s=t.style, k='-webkit-text-stroke';
        s.setProperty(k,'thick red');
        ['none','1px blue blue','blue 1px 2px','-1px','10%','blue initial','calc(2% + 1px)','1'].every(v=>{
            s.setProperty(k,v);return !CSS.supports(k,v) && s.getPropertyValue(k)==='thick red';
        }) && CSS.supports(k,'green calc(1em - 1px)') && CSS.supports(k,'var(--outline)')"), "true");
    assert_eq!(eval(&mut e, &mut p, "s.setProperty(k,'calc(1px - 2px)');getComputedStyle(t).getPropertyValue(k+'-width')"), "0px");
}

#[test]
fn stroke_lengths_compute_on_the_parent_but_currentcolor_resolves_on_the_child() {
    let (mut e, mut p) = page("div{--line:0.125em; -webkit-text-stroke:var(--line) currentColor; color:blue}
        span{font-size:16px; zoom:2; color:red}");
    assert_eq!(eval(&mut e, &mut p, "var t=document.getElementById('t'), k='-webkit-text-stroke',
        css=()=>getComputedStyle(t).getPropertyValue(k);css()"), "6px rgb(255, 0, 0)");
    assert_eq!(eval(&mut e, &mut p, "t.style.setProperty(k,'thin');css()"), "0.333333px rgb(255, 0, 0)");
    assert_eq!(eval(&mut e, &mut p, "t.style.setProperty(k,'initial');css()"), "0px rgb(255, 0, 0)");
    assert_eq!(eval(&mut e, &mut p, "t.style.setProperty(k,'unset');css()"), "6px rgb(255, 0, 0)");
    assert_eq!(eval(&mut e, &mut p, "t.style.setProperty(k,'inherit');css()"), "6px rgb(255, 0, 0)");
}

#[test]
fn text_stroke_follows_the_glyph_outlines_and_the_inherited_paint_order() {
    let pixels = |order: &str, fill: &str| {
        let (e, p) = page(&format!("div{{color:red;-webkit-text-fill-color:{fill};-webkit-text-stroke:4px lime;paint-order:{order}}}"));
        let image = e.snapshot(&p);
        let mut counts = [0; 2];
        for rgb in image.rgba.chunks_exact(4) {
            if rgb[0] > 200 && rgb[1] < 50 && rgb[2] < 50 { counts[0] += 1; }
            if rgb[1] > 200 && rgb[0] < 50 && rgb[2] < 50 { counts[1] += 1; }
        }
        counts
    };
    let normal = pixels("normal", "red");
    let behind = pixels("stroke fill", "red");
    let hollow = pixels("fill", "transparent");
    assert!(normal[1] > 100 && behind[1] > 100 && hollow[1] > 100, "{normal:?} {behind:?} {hollow:?}");
    assert!(behind[0] > normal[0] && behind[1] < normal[1]);
    assert_eq!(hollow[0], 0);
    assert_eq!(hollow[1], normal[1]);
}

#[test]
fn highlight_paint_ignores_prefixed_strokes_and_fill_colors() {
    let (mut e, mut p) = page("span{color:red;-webkit-text-stroke:3px lime}
        ::highlight(mark){background-color:blue}
        span::selection{color:red;background:blue;-webkit-text-fill-color:lime;-webkit-text-stroke:4px lime}");
    let green = |e: &Engine, p: &Page| e.snapshot(p).rgba.chunks_exact(4).filter(|px| px[1] > 220 && px[0] < 30).count();
    let before = green(&e, &p);
    assert!(before > 100);
    eval(&mut e, &mut p, "var t=document.getElementById('t').firstChild,r=new Range();
        r.setStart(t,0);r.setEnd(t,2);CSS.highlights.set('mark',new Highlight(r))");
    assert_eq!(green(&e, &p), 0);
    eval(&mut e, &mut p, "CSS.highlights.clear()");
    assert_eq!(green(&e, &p), before);
    eval(&mut e, &mut p, "getSelection().addRange(r)");
    assert_eq!(green(&e, &p), 0);
}

#[test]
fn highlight_between_words_preserves_the_neighbors_overhanging_outlines() {
    let (mut e, mut p) = page("span{-webkit-text-stroke:9px lime;color:red}
        span span{-webkit-text-stroke-width:0;background:blue}
        ::highlight(mark){background:blue}");
    eval(&mut e, &mut p, "var t=document.getElementById('t');t.textContent='W M W';
        var r=new Range();r.setStart(t.firstChild,1);r.setEnd(t.firstChild,4);
        CSS.highlights.set('mark',new Highlight(r))");
    let marked = e.snapshot(&p);
    eval(&mut e, &mut p, "CSS.highlights.clear();t.innerHTML='W<span> M </span>W'");
    let separate = e.snapshot(&p);
    let diff = marked.rgba.chunks_exact(4).zip(separate.rgba.chunks_exact(4)).filter(|(a,b)| a != b).count();
    assert_eq!(diff, 0);
}

/// Compare a used decoration color to the same explicitly colored line.
/// A transparent line is the negative control even for a sparse font.
fn check_decoration_ink(owner: &str, css: &str, expected: &str) {
    let (mut e, mut p) = page(&format!("div{{color:black}} {owner}{{text-decoration:underline;
        text-decoration-thickness:4px;text-underline-offset:6px;text-decoration-skip-ink:none}} {css}"));
    let initial = e.snapshot(&p);
    let color = eval(&mut e, &mut p, &format!("var el=document.querySelector('{owner}'),s=el.style;
        getComputedStyle(el).textDecorationColor"));
    assert_eq!(color, "rgb(0, 0, 0)");
    eval(&mut e, &mut p, "s.textDecorationColor='currentColor'");
    let current = e.snapshot(&p);
    eval(&mut e, &mut p, "s.textDecorationColor='transparent'");
    let none = e.snapshot(&p);
    eval(&mut e, &mut p, &format!("s.textDecorationColor='{expected}'"));
    let explicit = e.snapshot(&p);
    assert!(none.rgba != explicit.rgba, "invisible control for {css}");
    assert!(initial.rgba == explicit.rgba, "initial color for {css}");
    assert!(current.rgba == explicit.rgba, "currentColor for {css}");
}

#[test]
fn decoration_currentcolor_uses_the_text_stroke_of_the_decorating_box() {
    check_decoration_ink("span", "span{-webkit-text-stroke:thin red}", "red");
    check_decoration_ink("span", "div{-webkit-text-stroke:thin red}", "red");
    check_decoration_ink("div", "div{-webkit-text-stroke:thin red}span{-webkit-text-stroke-color:blue}", "red");
    check_decoration_ink("div", "span{-webkit-text-stroke:thin red}", "black");
}

#[test]
fn decoration_currentcolor_falls_back_to_the_fill_without_a_visible_stroke_color() {
    for selector in ["span", "div"] {
        for (stroke, expected) in [
            ("0 red", "lime"), ("thin transparent", "lime"),
            ("thin currentColor", "lime"), ("thin red", "red"),
        ] {
            check_decoration_ink("span", &format!("{selector}{{-webkit-text-fill-color:lime;-webkit-text-stroke:{stroke}}}"), expected);
        }
    }
}

#[test]
fn computed_styles_enumerate_standard_longhands_before_vendor_prefixes() {
    let (mut e, mut p) = page("");
    let names = eval(&mut e, &mut p, "var t=document.getElementById('t');
        Array.from(getComputedStyle(t)).join(',')");
    let props: Vec<_> = names.split(',').collect();
    for key in ["text-decoration-color", "zoom", "-webkit-text-fill-color",
                "-webkit-text-stroke-color", "-webkit-text-stroke-width"] {
        assert!(props.contains(&key), "{key} missing");
    }
    for pair in props.windows(2) {
        let compare = |s: &str| s.starts_with('-');
        assert!((compare(pair[0]), pair[0]) < (compare(pair[1]), pair[1]), "{pair:?}");
    }
    assert_eq!(eval(&mut e, &mut p, "Array.from(t.computedStyleMap().keys()).join(',')"), names);
}
