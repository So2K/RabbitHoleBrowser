//! `document.write` lets the collector run while the scripts it writes run: the same page gives the
//! same result with the collector off, collecting at every safe point (full and incremental), and
//! under stress the collector really runs inside the written scripts.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn load(html: &str) -> (Engine, Page) {
    let mut engine = Engine::new_bundled_fonts_only();
    engine.scripting = true;
    engine.loader.load_scripts = true;
    let mut page = engine.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    for _ in 0..5 {
        engine.tick(&mut page);
    }
    (engine, page)
}

fn started(page: &mut Page) -> i64 {
    page.memory_census().gc.iter().map(|g| g[3]).sum()
}

/// The written scripts do the work (allocation, closures kept in the outer script's variables); the outer
/// script only writes them.
fn written_page(rounds: usize) -> String {
    let mut writes = String::new();
    for i in 0..rounds {
        // Each written script allocates, keeps some objects reachable from a global, and writes more markup
        // (a nested write from a written script).
        writes.push_str(&format!(
            "document.write('<script>var j{i} = []; for (var q = 0; q < 300; q++) j{i}.push({{ q: q, a: [q, {i}] }}); keep.push(j{i}[7]); out.push({i} + \":\" + j{i}.length); document.write(\"<i id=n{i}>\" + j{i}[9].q + \"</i>\");<\\/script>');\n"
        ));
    }
    format!(
        "<!doctype html><body><script>var keep = [], out = [];\n{writes}</script><script>document.title = out.join(',') + '|' + keep.length + '|' + (keep[3] ? keep[3].q : 0) + '|' + document.querySelectorAll('i').length + '|' + (document.getElementById('n5') || {{ textContent: '' }}).textContent;</script></body>"
    )
}

#[test]
fn document_write_runs_its_scripts_with_the_collector_on() {
    let rounds = 12;
    let html = written_page(rounds);
    std::env::remove_var("RH_GC_STRESS");
    let (_e, plain_page) = load(&html);
    let expected = plain_page.title.clone();
    assert!(expected.starts_with("0:300,1:300"), "the page itself works: {expected}");
    assert!(expected.ends_with(&format!("|{rounds}|7|{rounds}|9")), "{expected}");
    let mut counts = Vec::new();
    for mode in ["full", "inc"] {
        std::env::set_var("RH_GC_STRESS", mode);
        let (_e, mut page) = load(&html);
        let got = page.title.clone();
        counts.push((mode, started(&mut page)));
        assert_eq!(got, expected, "{mode} stress differs");
    }
    // The same page without the written scripts: what the page's own start-up costs in collections.
    std::env::set_var("RH_GC_STRESS", "full");
    let (_e, mut bare) = load(&written_page(0));
    let bare_started = started(&mut bare);
    std::env::remove_var("RH_GC_STRESS");
    // Under full stress a collection runs at every safe point: the scripts the page writes add hundreds of
    // them when the collector may run inside `document.write`, and none when it may not.
    assert!(counts[0].1 - bare_started > 100, "the collector ran inside the written scripts: {counts:?}, without them {bare_started}");
}
