//! getBoundingClientRect through 3D transforms: rendering contexts, perspective and flattening.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(body: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    let page = engine.load_html(
        &format!("<!doctype html><style>html,body{{margin:0;padding:0}} div{{width:200px;height:200px}} .r45{{transform:rotateY(45deg)}} .rn45{{transform:rotateY(-45deg)}} .parent{{transform-style:preserve-3d}} .persp{{perspective:200px}}</style>{body}"),
        Url::parse("https://example.test/rects3d").unwrap(),
        Viewport { width: 800., height: 600. },
    );
    (engine, page)
}

fn width(engine: &Engine, page: &mut Page, id: &str) -> f32 {
    let out = engine.eval_in_page(page, &format!("document.getElementById('{id}').getBoundingClientRect().width"));
    out.trim_matches(|c| c == '\'' || c == '"').parse().unwrap()
}

#[test]
fn preserve_3d_accumulates_and_flat_parents_flatten() {
    let (engine, mut page) = load(
        r#"<div class="parent rn45"><div id=direct class="r45"></div></div>
           <div class="parent rn45"><div><div id=nested class="r45"></div></div></div>
           <div class="persp"><div id=persp class="r45"></div></div>
           <div class="persp"><div><div id=grand class="r45"></div></div></div>"#,
    );
    // The two rotations cancel inside one rendering context.
    assert!((width(&engine, &mut page, "direct") - 200.0).abs() < 0.5);
    // An intermediate element ends the context: the flattened child is rotated again.
    assert!((width(&engine, &mut page, "nested") - 100.0).abs() < 0.5, "{}", width(&engine, &mut page, "nested"));
    // The parent's perspective applies to its child, not to a grandchild.
    assert!((width(&engine, &mut page, "persp") - 161.0).abs() < 1.5, "{}", width(&engine, &mut page, "persp"));
    assert!((width(&engine, &mut page, "grand") - 141.42).abs() < 0.5);
}
