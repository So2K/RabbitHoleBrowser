//! Reading the scroll position after content above the viewport changed
//! reports the position scroll anchoring moved to.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

#[test]
fn reading_scroll_top_applies_the_anchoring_adjustment() {
    let mut engine = Engine::new_bundled_fonts_only();
    let mut page = engine.load_html(
        "<!doctype html><style>body{margin:0;height:4000px} div{height:100px}</style><div id=a>abc</div><div>def</div>",
        Url::parse("https://example.test/anchor").unwrap(),
        Viewport { width: 800., height: 600. },
    );
    let result = engine.eval_in_page(
        &mut page,
        "document.scrollingElement.scrollTop = 150; document.getElementById('a').style.height = '200px'; String(document.scrollingElement.scrollTop)",
    );
    assert_eq!(result.trim_matches(|c| c == '\'' || c == '"'), "250");
}
