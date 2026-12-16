//! The host's event tasks (`DOMContentLoaded`, `load`, `select`, `selectionchange` and the load and error events of
//! script elements) let the collector run while the page's listeners run: the same page gives the same result
//! with the collector off, collecting at every safe point (full and incremental), and under stress the collector
//! really runs inside the listeners.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(html: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    let mut page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    for _ in 0..8 {
        engine.tick(&mut page);
    }
    (engine, page)
}

fn started(page: &mut Page) -> i64 {
    page.memory_census().gc.iter().map(|g| g[3]).sum()
}

/// Every listener allocates, keeps a few objects reachable from a global and records what it saw.
fn page(listeners: bool) -> String {
    let body = |tag: &str| {
        format!("function() {{ var t = []; for (var q = 0; q < 400; q++) t.push({{ q: q, a: [q, '{tag}'] }}); keep.push(t[11]); out.push('{tag}:' + t.length + ':' + t[399].a[1]); }}")
    };
    let wire = if listeners {
        format!(
            "document.addEventListener('DOMContentLoaded', {dom}); addEventListener('load', {load}); \
             var i = document.getElementById('i'); i.addEventListener('select', {sel}); document.addEventListener('selectionchange', {chg}); \
             i.select(); i.setSelectionRange(1, 2); \
             var s = document.createElement('script'); s.setAttribute('src', ''); s.addEventListener('error', {err}); document.body.appendChild(s);",
            dom = body("dom"), load = body("load"), sel = body("sel"), chg = body("chg"), err = body("err"),
        )
    } else {
        String::new()
    };
    format!(
        "<!doctype html><body><input id=i value=hello><script>var keep = [], out = []; {wire}</script>\
         <script>addEventListener('load', function() {{ setTimeout(function() {{ document.title = out.slice().sort().join(',') + '|' + keep.length + '|' + (keep[1] ? keep[1].q : 0); }}, 0); }});</script></body>"
    )
}

#[test]
fn event_tasks_run_their_listeners_with_the_collector_on() {
    let html = page(true);
    std::env::remove_var("RH_GC_STRESS");
    let (_e, plain_page) = load(&html);
    let expected = plain_page.title.clone();
    for tag in ["dom:400:dom", "load:400:load", "err:400:err"] {
        assert!(expected.contains(tag), "the page itself works ({tag}): {expected}");
    }
    let mut counts = Vec::new();
    for mode in ["full", "inc"] {
        std::env::set_var("RH_GC_STRESS", mode);
        let (_e, mut p) = load(&html);
        let got = p.title.clone();
        counts.push((mode, started(&mut p)));
        assert_eq!(got, expected, "{mode} stress differs");
    }
    std::env::set_var("RH_GC_STRESS", "full");
    let (_e, mut bare) = load(&page(false));
    let bare_started = started(&mut bare);
    std::env::remove_var("RH_GC_STRESS");
    // Each listener adds at least a few hundred safe points; without the marking the collector cannot run in them.
    assert!(counts[0].1 - bare_started > 100, "the collector ran inside the listeners: {counts:?}, without them {bare_started}");
}

/// MutationObserver callbacks run from the host's notification job; they allocate and mutate the document.
fn observer_page(listeners: bool) -> String {
    let wire = if listeners {
        "var mo = new MutationObserver(function (recs) { var t = []; for (var q = 0; q < 400; q++) t.push({ q: q, a: [q] }); keep.push(t[13]); out.push('mo:' + recs.length + ':' + t[399].q); \
         if (out.length < 12) document.getElementById('box').appendChild(document.createElement('b')); }); \
         mo.observe(document.getElementById('box'), { childList: true }); \
         for (var i = 0; i < 4; i++) document.getElementById('box').appendChild(document.createElement('i'));"
    } else {
        ""
    };
    format!(
        "<!doctype html><body><div id=box></div><script>var keep = [], out = []; {wire}</script>\
         <script>addEventListener('load', function() {{ setTimeout(function() {{ document.title = out.join(',') + '|' + keep.length + '|' + (keep[1] ? keep[1].q : 0) + '|' + document.getElementById('box').children.length; }}, 0); }});</script></body>"
    )
}

#[test]
fn mutation_observer_callbacks_run_with_the_collector_on() {
    let html = observer_page(true);
    std::env::remove_var("RH_GC_STRESS");
    let (_e, plain_page) = load(&html);
    let expected = plain_page.title.clone();
    assert!(expected.starts_with("mo:"), "the page itself works: {expected}");
    let mut counts = Vec::new();
    for mode in ["full", "inc"] {
        std::env::set_var("RH_GC_STRESS", mode);
        let (_e, mut p) = load(&html);
        let got = p.title.clone();
        counts.push((mode, started(&mut p)));
        assert_eq!(got, expected, "{mode} stress differs");
    }
    std::env::set_var("RH_GC_STRESS", "full");
    let (_e, mut bare) = load(&observer_page(false));
    let bare_started = started(&mut bare);
    std::env::remove_var("RH_GC_STRESS");
    assert!(counts[0].1 - bare_started > 100, "the collector ran inside the observer callbacks: {counts:?}, without them {bare_started}");
}
