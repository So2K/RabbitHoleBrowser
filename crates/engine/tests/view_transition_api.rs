//! The same-document View Transitions API against the real engine: the state
//! machine's phases, the duplicate name checks of the captures and the
//! `:active-view-transition` pseudo-classes.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};
use std::time::{Duration, Instant};

fn load(html: &str) -> (Engine, Page) {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e.loader.load_scripts = true;
    let page = e.load_html(html, Url::parse("https://example.test/").unwrap(), Viewport { width: 800.0, height: 600.0 });
    (e, page)
}

/// Run `js` (which sets `window.result` when done) and tick the page until it did.
fn run(e: &Engine, page: &mut Page, js: &str) -> String {
    e.eval_in_page(page, &format!("window.result = undefined; {js}; 0"));
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let _ = e.tick(page);
        let r = e.eval_in_page(page, "String(window.result)");
        if r.trim_matches('\'') != "undefined" || Instant::now() > deadline {
            return r.trim_matches(|c| c == '\'' || c == '"').to_string();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

const PAGE: &str = "<!doctype html><style>
  #a, #b { width: 50px; height: 50px; }
  #a { view-transition-name: card; }
  :root:active-view-transition { --vt: on; }
  :root:active-view-transition-type(slide) { --kind: slide; }
</style><div id=a></div><div id=b></div>";

#[test]
fn a_transition_with_unique_names_runs_and_finishes() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const log = [];
        const root = () => getComputedStyle(document.documentElement);
        log.push('before=' + root().getPropertyValue('--vt'));
        const t = document.startViewTransition({ update() { log.push('update=' + root().getPropertyValue('--vt') + '/' + root().getPropertyValue('--kind')); }, types: ['slide'] });
        t.finished.then(() => { log.push('after=' + root().getPropertyValue('--vt') + '/' + document.activeViewTransition); window.result = log.join(' '); });
    "#);
    assert_eq!(r, "before= update=on/slide after=/null");
}

#[test]
fn duplicate_names_in_the_old_state_skip_the_transition() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        document.getElementById('b').style.viewTransitionName = 'card';
        const t = document.startViewTransition(() => {});
        t.ready.catch((x) => { window.result = x.name; });
    "#);
    assert_eq!(r, "InvalidStateError");
}

#[test]
fn duplicate_names_in_the_new_state_skip_the_transition() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const t = document.startViewTransition(() => { document.getElementById('b').style.viewTransitionName = 'card'; });
        t.ready.catch((x) => { window.result = x.name; });
    "#);
    assert_eq!(r, "InvalidStateError");
}

#[test]
fn elements_without_a_box_do_not_count_as_duplicates() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const b = document.getElementById('b');
        b.style.viewTransitionName = 'card';
        b.style.display = 'none';
        document.startViewTransition(() => {}).ready.then(() => { window.result = 'ready'; }, (x) => { window.result = x.name; });
    "#);
    assert_eq!(r, "ready");
}
