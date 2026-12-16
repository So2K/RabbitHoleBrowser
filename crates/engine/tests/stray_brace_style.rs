//! A stray closing brace inside a style attribute is junk in the declaration
//! list: the document must still finish loading and keep the valid declarations.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};
use std::sync::mpsc;
use std::time::Duration;

fn load_within_deadline(html: &'static str, probe: &'static str) -> String {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut engine = Engine::new_bundled_fonts_only();
        let mut page = engine.load_html(html, Url::parse("about:blank").unwrap(), Viewport { width: 800.0, height: 600.0 });
        let _ = tx.send(engine.eval_in_page(&mut page, probe));
    });
    rx.recv_timeout(Duration::from_secs(60)).expect("the document did not finish loading")
}

#[test]
fn stray_closing_brace_in_a_style_attribute_does_not_stall_loading() {
    let r = load_within_deadline(
        r#"<!doctype html><div style="color:red;}">x</div>"#,
        "document.readyState+'|'+getComputedStyle(document.querySelector('div')).color",
    );
    assert_eq!(r, "'complete|rgb(255, 0, 0)'");
}

#[test]
fn stray_closing_brace_after_several_declarations_keeps_them() {
    let r = load_within_deadline(
        r#"<!doctype html><p>a</p><button style="border:1px solid black;width:30px;display:flex;align-items:center;}">x</button>"#,
        "document.readyState+'|'+getComputedStyle(document.querySelector('button')).display",
    );
    assert_eq!(r, "'complete|flex'");
}
