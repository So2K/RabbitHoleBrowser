//! `document.styleSheets` is cached between reads; the cache must follow
//! every change that is visible in rendering.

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
fn cached_style_sheet_list_follows_edits_and_rendering() {
    let (e, mut page) = load("<!doctype html><style id=s>#p { color: rgb(255, 0, 0) }</style><p id=p>x</p>");
    let r = eval(
        &e,
        &mut page,
        "const col = () => getComputedStyle(document.getElementById('p')).color; \
         const out = [document.styleSheets.length, col()]; \
         for (let i = 0; i < 50; i++) document.styleSheets[0].cssRules.length; \
         document.styleSheets[0].insertRule('#p { color: rgb(0, 0, 255) }', 1); out.push(col()); \
         document.styleSheets[0].disabled = true; out.push(col()); \
         document.styleSheets[0].disabled = false; out.push(col()); \
         const n = document.createElement('style'); n.textContent = '#p { color: rgb(0, 128, 0) }'; document.head.appendChild(n); \
         out.push(document.styleSheets.length, col()); \
         n.remove(); out.push(document.styleSheets.length, col()); \
         out.join('|')",
    );
    assert_eq!(r, "1|rgb(255, 0, 0)|rgb(0, 0, 255)|rgb(0, 0, 0)|rgb(0, 0, 255)|2|rgb(0, 128, 0)|1|rgb(0, 0, 255)");
}
