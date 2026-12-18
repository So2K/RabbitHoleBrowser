//! A web font reached only through generated content (`::before` / `::after`)
//! of an element inserted after the page loaded (icon fonts of widgets built
//! by script) is loaded and used.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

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

fn page(body: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    engine.loader.load_images = false;
    let url = format!("data:font/ttf;base64,{}", base64(MONO));
    let html = format!(
        "<!doctype html><style>body{{margin:0;font:20px sans-serif}}\
         @font-face{{font-family:'Late Icons';src:url({url}) format('truetype')}}\
         .w{{display:inline-block}}.w::after{{content:'iiiiiiii';font-family:'Late Icons'}}</style>{body}"
    );
    let loaded = engine.loader.load_html(&html, Url::parse("https://example.test/late").unwrap(), VIEWPORT);
    let page = engine.build_page(loaded, VIEWPORT);
    (engine, page)
}

fn width_of(engine: &Engine, page: &mut Page, id: &str) -> f32 {
    for _ in 0..50 {
        let _ = engine.tick(page);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    page.rect_of(page.doc.element_by_id(id).unwrap()).unwrap().w
}

#[test]
fn font_of_generated_content_of_an_inserted_element_loads() {
    // Present from the start: the font is picked up by the first load.
    let (engine, mut fixed) = page("<span class=w id=a></span>");
    let expected = width_of(&engine, &mut fixed, "a");
    // Inserted later by script: the page had no use for the font before.
    let (engine, mut late) = page("<div id=host></div><script>setTimeout(function(){var s=document.createElement('span');s.className='w';s.id='a';document.getElementById('host').appendChild(s)},20)</script>");
    let got = width_of(&engine, &mut late, "a");
    assert!(expected > 100.0, "the icon font is not used in the reference page: {expected}");
    assert_eq!(got, expected);
}
