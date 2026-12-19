//! Only changes that can reach an observation should cause another measurement.
use rabbithole_engine::{net::Url, Engine, Page, Viewport};
use std::time::Duration;

fn open(extra: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    let url = Url::parse("https://example.test/").unwrap();
    let html = format!(r#"<!doctype html><style>
        body {{margin:0}} div {{width:50px;height:40px}}
        @keyframes slide {{from {{transform:translateX(1px)}} to {{transform:translateX(1500px)}}}}
        #moving {{animation:slide 60s linear infinite}}
        </style><div id=moving><div id=child></div></div><div id=outside></div>
        <script>
        var log = [], checks = 0;
        var target = document.getElementById('outside');
        var measure = target.getBoundingClientRect;
        target.getBoundingClientRect = function() {{ ++checks; return measure.call(this); }};
        var io = new IntersectionObserver(es => log.push(...es.map(e => e.target.id+'='+e.isIntersecting)));
        io.observe(target);
        {extra}
        </script>"#);
    let mut page = engine.load_html(&html, url, Viewport { width: 400.0, height: 300.0 });
    step(&mut engine, &mut page, 1);
    step(&mut engine, &mut page, 1);
    assert_eq!(engine.eval_in_page(&mut page, "log.includes('outside=true') && checks > 0"), "true");
    (engine, page)
}

fn step(engine: &mut Engine, page: &mut Page, seconds: u64) {
    engine.start -= Duration::from_secs(seconds);
    engine.tick(page);
    engine.update_rendering(page);
}

#[test]
fn an_unrelated_transform_skips_remeasurement_until_the_observed_box_moves() {
    let (mut e, mut p) = open("");
    let before = e.eval_in_page(&mut p, "checks");
    let left = e.eval_in_page(&mut p, "moving.getBoundingClientRect().left");
    for _ in 0..4 {
        step(&mut e, &mut p, 1);
    }
    assert_ne!(left, e.eval_in_page(&mut p, "moving.getBoundingClientRect().left"));
    assert_eq!(e.eval_in_page(&mut p, "checks"), before);
    e.eval_in_page(&mut p, "target.style.marginLeft='1000px'");
    step(&mut e, &mut p, 1);
    assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true,outside=false'");
}

#[test]
fn moving_an_observed_element_or_its_ancestor_still_crosses_the_threshold() {
    let (mut e, mut p) = open("io.observe(moving); io.observe(child);");
    step(&mut e, &mut p, 30);
    assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true,moving=true,child=true,moving=false,child=false'");
    e.eval_in_page(&mut p, "io.unobserve(moving); io.unobserve(child);");
    step(&mut e, &mut p, 1);
    let before = e.eval_in_page(&mut p, "checks");
    step(&mut e, &mut p, 1);
    assert_eq!(e.eval_in_page(&mut p, "checks"), before);
}

#[test]
fn reparenting_and_new_registrations_use_the_current_tree() {
    let (mut e, mut p) = open("");
    e.eval_in_page(&mut p, "moving.appendChild(target);");
    step(&mut e, &mut p, 1);
    step(&mut e, &mut p, 30);
    assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true,outside=false'");
    e.eval_in_page(&mut p, "io.disconnect(); io.observe(child)");
    step(&mut e, &mut p, 1);
    step(&mut e, &mut p, 28);
    assert_eq!(e.eval_in_page(&mut p, "log.slice(-2).join()"), "'child=false,child=true'");
}

#[test]
fn a_transform_on_the_host_moves_its_shadow_target() {
    let (mut e, mut p) = open("");
    let setup = "var h = document.getElementById('moving'); var root = h.attachShadow({mode:'open'}); root.appendChild(target); target.style.cssText='display:block;width:40px;height:40px'; target.isConnected";
    assert_eq!(e.eval_in_page(&mut p, setup), "true");
    step(&mut e, &mut p, 1);
    let before = e.eval_in_page(&mut p, "checks");
    step(&mut e, &mut p, 30);
    assert_ne!(e.eval_in_page(&mut p, "checks"), before);
    assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true,outside=false'");
}

#[test]
fn visibility_observations_keep_checking_for_unrelated_occluders() {
    let (mut e, mut p) = open("var v = new IntersectionObserver(() => {}, {trackVisibility:true, delay:100}); v.observe(target);");
    let before = e.eval_in_page(&mut p, "checks");
    step(&mut e, &mut p, 1);
    assert_ne!(e.eval_in_page(&mut p, "checks"), before);
}

#[test]
fn round_trip_adoption_keeps_the_observation_on_the_new_box() {
    for document in ["document.implementation.createHTMLDocument('aux')", "document.body.appendChild(document.createElement('iframe')).contentDocument"] {
        let (mut e, mut p) = open("");
        let setup = format!(r#"
            var other = {document};
            other.adoptNode(target);
            moving.appendChild(target);
            target === document.getElementById('outside') && target.isConnected
        "#);
        assert_eq!(e.eval_in_page(&mut p, &setup), "true", "{document}");
        step(&mut e, &mut p, 1);
        assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true'");
        step(&mut e, &mut p, 30);
        assert_eq!(e.eval_in_page(&mut p, "target.getBoundingClientRect().left > innerWidth"), "true");
        assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true,outside=false'", "{document}");

        // Returning outside the animated subtree restores the skip.
        e.eval_in_page(&mut p, "document.body.appendChild(target)");
        step(&mut e, &mut p, 1);
        let before = e.eval_in_page(&mut p, "checks");
        step(&mut e, &mut p, 1);
        assert_eq!(e.eval_in_page(&mut p, "checks"), before, "{document}");
    }
}

#[test]
fn an_adopted_explicit_root_also_updates_the_transform_index() {
    // Keep the observed target outside this root so its own ancestor
    // chain cannot mask a stale root ID.
    let (mut e, mut p) = open(r#"
        var scope = document.body.appendChild(document.createElement('div'));
        var scoped = new IntersectionObserver(() => {}, {root: scope});
        scoped.observe(target);
    "#);
    let setup = r#"
        var aux = document.implementation.createHTMLDocument('aux');
        aux.adoptNode(scope);
        moving.appendChild(scope);
        scoped.root === scope && scope.isConnected
    "#;
    assert_eq!(e.eval_in_page(&mut p, setup), "true");
    step(&mut e, &mut p, 1);
    let before = e.eval_in_page(&mut p, "checks");
    step(&mut e, &mut p, 1);
    assert_ne!(e.eval_in_page(&mut p, "checks"), before);
    e.eval_in_page(&mut p, "scoped.disconnect()");
    step(&mut e, &mut p, 1);
    let after = e.eval_in_page(&mut p, "checks");
    step(&mut e, &mut p, 1);
    assert_eq!(e.eval_in_page(&mut p, "checks"), after);
}

#[test]
fn an_anchor_outside_an_animated_subtree_crosses_in_the_current_frame() {
    let (mut e, mut p) = open("");
    e.eval_in_page(&mut p, r#"
        moving.style.anchorName = '--m';
        target.style.cssText = 'position:absolute;position-anchor:--m;left:anchor(right);top:0';
    "#);
    step(&mut e, &mut p, 1);
    assert_eq!(e.eval_in_page(&mut p, "target.getBoundingClientRect().right < innerWidth"), "true");
    step(&mut e, &mut p, 30);
    assert_eq!(e.eval_in_page(&mut p, "target.getBoundingClientRect().left > innerWidth"), "true");
    assert_eq!(e.eval_in_page(&mut p, "log.join()"), "'outside=true,outside=false'");
}

#[test]
fn resize_observer_reports_the_current_animated_width() {
    let (mut e, mut p) = open("");
    e.eval_in_page(&mut p, r#"
        var rules = document.createElement('style');
        rules.textContent = '@keyframes grow {from {width:50px} to {width:1000px}}';
        document.head.appendChild(rules);
        target.style.animation = 'grow 60s linear forwards';
        var width = 0;
        new ResizeObserver(es => width = es[0].contentRect.width).observe(target);
    "#);
    step(&mut e, &mut p, 1);
    step(&mut e, &mut p, 10);
    assert_eq!(e.eval_in_page(&mut p, "width > 100 && width === target.getBoundingClientRect().width"), "true");
}
