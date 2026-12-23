//! `prefers-color-scheme: dark`. The answer is shared by the whole process,
//! so this file holds a single test.

use rabbithole_engine::gfx::Color;
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(html: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    let page = e.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    (e, page)
}

#[test]
fn only_pages_that_ask_for_it_turn_dark() {
    let both = "<!doctype html><meta name=color-scheme content='light dark'><p id=t>text</p>";
    let query = "<!doctype html><style>@media (prefers-color-scheme:dark){body{background:rgb(1,2,3)}}</style><p id=t>text</p>";
    let plain = "<!doctype html><p id=t>text</p>";
    let color = "getComputedStyle(t).color + ' ' + matchMedia('(prefers-color-scheme: dark)').matches";
    let (e, mut page) = load(both);
    assert_eq!(page.background, Color::TRANSPARENT);
    assert!(e.eval_in_page(&mut page, color).contains("rgb(0, 0, 0) false"));

    rabbithole_engine::css::media::set_prefers_dark(true);
    let (e, mut page) = load(both);
    assert_eq!(page.background, Color::rgb(18, 18, 18));
    assert!(e.eval_in_page(&mut page, color).contains("rgb(255, 255, 255) true"));
    let (_, page) = load(query);
    assert_eq!(page.background, Color::rgb(1, 2, 3));
    // The tag may be written by a script, and change.
    let (mut e, mut page) = load(plain);
    for (content, background) in [("dark", Color::rgb(18, 18, 18)), ("light", Color::TRANSPARENT)] {
        e.eval_in_page(&mut page, &format!("{{ const m = document.querySelector('meta') || document.head.appendChild(document.createElement('meta')); m.name = 'color-scheme'; m.content = '{content}'; }}"));
        e.present(&mut page);
        assert_eq!(page.background, background, "{content}");
    }
    // A page that says nothing stays black on white.
    let (e, mut page) = load(plain);
    assert_eq!(page.background, Color::TRANSPARENT);
    assert!(e.eval_in_page(&mut page, color).contains("rgb(0, 0, 0) true"));
}
