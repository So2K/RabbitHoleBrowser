//! With a compositor (`Engine::set_compositor_layers`) an element whose
//! running animation changes only its transform and opacity is recorded as an
//! animated run of the display list; the page's canvas then stays valid for
//! it ([`Engine::only_animation_changed`]) while the animation ticks. Without
//! the compositor, nothing is recorded and the list is today's.
use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};
use std::time::Duration;

const PAGE: &str = "<!doctype html><style>
body{margin:0} #a{position:absolute;left:10px;top:10px;width:50px;height:50px;background:red;animation:k 2s linear infinite}
#b{position:absolute;left:100px;top:10px;width:50px;height:50px;background:blue;animation:w 2s linear infinite}
#c{position:absolute;left:200px;top:10px;width:50px;height:50px;background:green}
@keyframes k{from{transform:translateX(0);opacity:1}to{transform:translateX(100px);opacity:.5}}
@keyframes w{from{width:50px}to{width:90px}}
</style><div id=a></div><div id=b></div><div id=c></div>";

fn load() -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    let p = e.load_html(PAGE, Url::parse("https://example.test/").unwrap(), Viewport { width: 400.0, height: 200.0 });
    (e, p)
}

fn step(e: &Engine, p: &mut Page) {
    std::thread::sleep(Duration::from_millis(20));
    e.tick(p);
    e.flush_display_list(p);
}

#[test]
fn only_transform_and_opacity_animations_are_promoted_and_only_with_a_compositor() {
    let (e, mut p) = load();
    step(&e, &mut p);
    assert!(p.display_list.animated.is_empty(), "off by default");
    e.set_compositor_layers(&mut p, true);
    step(&e, &mut p);
    let nodes: Vec<_> = p.display_list.animated.iter().map(|r| r.node).collect();
    assert_eq!(nodes, vec![p.doc.element_by_id("a").unwrap()], "#b animates its width, #c does not animate");
    e.set_compositor_layers(&mut p, false);
    e.flush_display_list(&mut p);
    assert!(p.display_list.animated.is_empty(), "switched off again");
}

#[test]
fn a_tick_that_only_moves_the_promoted_element_keeps_the_painted_canvas() {
    let (e, mut p) = load();
    // (The width animation of #b is a change of its own, not the compositor's.)
    let b = p.doc.element_by_id("b").unwrap();
    p.doc.set_attr(b, "style", Some("animation:none"));
    e.restyle(&mut p);
    e.set_compositor_layers(&mut p, true);
    step(&e, &mut p);
    assert!(!e.only_animation_changed(&mut p), "nothing was painted yet");
    // ... and one that animates its width makes a tick more than the compositor's.

    e.mark_painted(&mut p, (0.0, 0.0));
    let before = p.display_list.animated[0].values(&p.display_list.items).unwrap();
    for _ in 0..3 {
        step(&e, &mut p);
    }
    let after = p.display_list.animated[0].values(&p.display_list.items).unwrap();
    assert_ne!(before, after, "the animation advanced");
    assert!(e.only_animation_changed(&mut p));
    // Another change (a color) is not the animation.
    let c = p.doc.element_by_id("c").unwrap();
    p.doc.set_attr(c, "style", Some("background:black"));
    e.restyle(&mut p);
    e.flush_display_list(&mut p);
    assert!(!e.only_animation_changed(&mut p));
}

#[test]
fn the_values_of_a_run_are_the_animated_ones_and_the_neutral_items_are_not() {
    let (e, mut p) = load();
    e.set_compositor_layers(&mut p, true);
    step(&e, &mut p);
    step(&e, &mut p);
    let run = p.display_list.animated[0];
    let (m, opacity) = run.values(&p.display_list.items).unwrap();
    assert!(m[4] > 0.0 && m[4] <= 100.0 && (m[0], m[3]) == (1.0, 1.0), "{m:?}");
    assert!((0.5..=1.0).contains(&opacity));
    let neutral = run.neutral_items(&p.display_list.items);
    assert!(matches!(neutral[run.transform - run.start], rabbithole_engine::layout::DisplayItem::PushTransform([1.0, 0.0, 0.0, 1.0, 0.0, 0.0])));
    assert!(matches!(neutral[run.pop_layer - run.start], rabbithole_engine::layout::DisplayItem::PopLayer(o) if o == 1.0));
}
