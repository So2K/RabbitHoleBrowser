//! Caret geometry uses input-value byte offsets, not masked-text byte offsets.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

fn setup() -> (Engine, rabbithole_engine::Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    let page = engine.load_html(
        "<!doctype html><style>input{font:20px sans-serif;letter-spacing:3px}</style><input id=secret type=password placeholder=Password><input id=plain>",
        Url::parse("https://example.test/signin").unwrap(),
        Viewport { width: 640., height: 360. },
    );
    (engine, page)
}

#[test]
fn password_caret_after_typing_uses_mask_character_boundaries() {
    let (engine, mut page) = setup();
    let secret = page.doc.element_by_id("secret").unwrap();
    for value in ["a", "abc", "é😀a", "e\u{301}"] {
        page.set_control_text(secret, value);
        engine.restyle(&mut page);
        let run = page.text_runs().into_iter().find(|r| r.node == Some(secret)).unwrap();
        assert_eq!(&*run.text, "•".repeat(value.chars().count()));
        let start = page.caret_x(&page.fonts, secret, 0).unwrap();
        for (count, (offset, _)) in value.char_indices().chain(std::iter::once((value.len(), ' '))).enumerate() {
            let x = page.caret_x(&page.fonts, secret, offset).unwrap();
            let expected = page.fonts.measure(run.font, run.size, &"•".repeat(count))
                + run.letter_spacing * count as f32;
            assert!((x - start - expected).abs() < 0.01, "value={value:?}, offset={offset}, x={x}");
        }
        // The layout and its normal painting path must remain usable after editing.
        let frame = engine.snapshot(&page);
        assert!(!frame.rgba.is_empty());
    }
    page.set_control_text(secret, "");
    engine.restyle(&mut page);
    assert!(page.caret_x(&page.fonts, secret, 0).unwrap().is_finite());
}

#[test]
fn caret_clamps_stale_and_interior_unicode_offsets() {
    let (engine, mut page) = setup();
    let plain = page.doc.element_by_id("plain").unwrap();
    page.set_control_text(plain, "•");
    engine.restyle(&mut page);
    let start = page.caret_x(&page.fonts, plain, 0).unwrap();
    assert_eq!(page.caret_x(&page.fonts, plain, 1), Some(start));
    assert_eq!(page.caret_x(&page.fonts, plain, 2), Some(start));
    let end = page.caret_x(&page.fonts, plain, "•".len()).unwrap();
    assert!(end > start);
    assert_eq!(page.caret_x(&page.fonts, plain, usize::MAX), Some(end));
    let secret = page.doc.element_by_id("secret").unwrap();
    page.set_control_text(secret, "é😀");
    engine.restyle(&mut page);
    let start = page.caret_x(&page.fonts, secret, 0).unwrap();
    let after_first = page.caret_x(&page.fonts, secret, 2).unwrap();
    assert_eq!(page.caret_x(&page.fonts, secret, 1), Some(start));
    for offset in 3..6 {
        assert_eq!(page.caret_x(&page.fonts, secret, offset), Some(after_first));
    }
    assert!(page.caret_x(&page.fonts, secret, usize::MAX).unwrap() > after_first);
}

#[test]
fn a_multi_line_field_places_its_caret_line_by_line() {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = false;
    let mut page = engine.load_html(
        "<!doctype html><style>textarea{font:20px/30px sans-serif;width:200px;height:300px;padding:0;border:0}</style><textarea id=t></textarea>",
        Url::parse("https://example.test/").unwrap(),
        Viewport { width: 640., height: 360. },
    );
    let t = page.doc.element_by_id("t").unwrap();
    let value = "one\n\nthree and more words that wrap\nlast\n";
    page.set_control_text(t, value);
    engine.restyle(&mut page);
    let caret = |at: usize| page.control_caret(&page.fonts, t, at).unwrap();
    let line = |at: usize| ((caret(at).y + caret(at).h / 2.0) / 30.0) as usize;
    assert_eq!((line(0), line(3), line(4), line(5)), (0, 0, 1, 2));
    let last = value.find("last").unwrap();
    assert!(line(last) >= 4, "the long line wraps: {}", line(last));
    assert_eq!(line(value.len()), line(last) + 1, "the empty line after the last break");
    assert!((caret(4).x - caret(0).x).abs() < 0.01);
    // A click goes to the line under it and arrows move between lines.
    assert_eq!(page.control_offset_at(&page.fonts, t, 0.0, 45.0), Some(4));
    assert_eq!(page.control_offset_at(&page.fonts, t, 0.0, 75.0), Some(5));
    assert_eq!(page.control_offset_at(&page.fonts, t, 190.0, 15.0), Some(3));
    assert_eq!(page.control_line_move(&page.fonts, t, 0, 1, 0.0), Some(4));
    assert_eq!(page.control_line_move(&page.fonts, t, 5, -2, caret(1).x), Some(1));
    assert_eq!(page.control_line_move(&page.fonts, t, 1, -1, 0.0), Some(0));
    assert_eq!(page.control_line_bounds(t, last + 2), Some((last, last + 4)));
    assert_eq!(page.control_selection_rects(&page.fonts, t, 0, 7).len(), 3);
}
