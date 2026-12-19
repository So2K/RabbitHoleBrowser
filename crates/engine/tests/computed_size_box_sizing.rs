//! The resolved `width` and `height` are the used size of the box the
//! property sizes: the border box under `box-sizing: border-box`.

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
fn resolved_size_follows_box_sizing() {
    let (e, mut page) = load(
        "<!doctype html><style>div { width: 100px; height: 40px; padding: 7px; border: 3px solid } #b { box-sizing: border-box }</style><div id=a></div><div id=b></div>",
    );
    let js = "['a', 'b'].map(i => { const c = getComputedStyle(document.getElementById(i)); const r = document.getElementById(i).getBoundingClientRect(); return c.width + '/' + c.height + '/' + r.width + '/' + r.height; }).join(' ')";
    assert_eq!(eval(&e, &mut page, js), "100px/40px/120/60 100px/40px/100/40");
}

#[test]
fn writing_back_the_resolved_size_keeps_the_box() {
    let (e, mut page) = load("<!doctype html><button id=b style=\"box-sizing: border-box; padding: 7px\">go</button>");
    let js = "const b = document.getElementById('b'); const w = b.getBoundingClientRect().width; const c = getComputedStyle(b); b.style.setProperty('width', c.getPropertyValue('width')); b.style.setProperty('height', c.getPropertyValue('height')); String(Math.abs(b.getBoundingClientRect().width - w) < 0.01)";
    assert_eq!(eval(&e, &mut page, js), "true");
}
