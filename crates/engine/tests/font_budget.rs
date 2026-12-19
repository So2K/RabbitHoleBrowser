//! A font service declares every weight of a family; with more faces in
//! use than the fetch budget allows, only the weights the page asks for are
//! fetched, so a family declared after them (an icon font) is still loaded.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Viewport};

const MONO: &[u8] = include_bytes!("../../../assets/fonts/DejaVuSansMono.ttf");
const VIEWPORT: Viewport = Viewport { width: 500.0, height: 200.0 };

fn base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[test]
fn faces_for_unused_weights_do_not_use_up_the_font_budget() {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.loader.load_images = false;
    let icons = format!("data:font/ttf;base64,{}", base64(MONO));
    let filler = "data:font/ttf;base64,AAAAAAAA";
    let mut css = String::new();
    for i in 0..40 {
        css.push_str(&format!("@font-face{{font-family:'Many Weights';src:url({filler}) format('truetype');font-weight:{}}}", 100 + i * 20));
    }
    css.push_str(&format!("@font-face{{font-family:'Late Icons';src:url({icons}) format('truetype')}}"));
    let html = format!("<!doctype html><style>{css}p{{font:400 20px 'Many Weights'}}i{{font:20px 'Late Icons'}}</style><p>text</p><i>iiiiiiii</i>");
    let loaded = engine.loader.load_html(&html, Url::parse("https://example.test/budget").unwrap(), VIEWPORT);
    let mut page = engine.build_page_unscripted(loaded, VIEWPORT);
    let status = engine.eval_in_page(&mut page, "[...document.fonts].filter(f => f.family === 'Late Icons').map(f => f.status).join()");
    assert_eq!(status.trim_matches('\''), "loaded");
}
