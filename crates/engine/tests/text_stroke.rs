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
