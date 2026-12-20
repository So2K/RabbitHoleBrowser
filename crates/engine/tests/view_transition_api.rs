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

#[test]
fn scoped_capture_disconnected_still_runs_callback_and_forwards_its_error() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const node = document.createElement('section');
        const error = new Error('callback');
        let calls = 0;
        const t = node.startViewTransition(() => { ++calls; throw error; });
        const before = [node.activeViewTransition === null, calls];
        Promise.all([t.ready.catch(e => e.name), t.updateCallbackDone.catch(e => e === error),
                     t.finished.catch(e => e === error)])
          .then(x => result = [...before, ...x, calls].join(','));
    "#);
    assert_eq!(r, "true,0,InvalidStateError,true,true,1");
}

#[test]
fn scoped_capture_document_element_shares_the_documents_transition() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const root = document.documentElement;
        const calls = [];
        const old = document.startViewTransition(() => calls.push(1));
        const first = root.activeViewTransition === old;
        const t = root.startViewTransition(() => calls.push(2));
        const second = t.transitionRoot === root && document.activeViewTransition === t;
        Promise.all([old.ready.catch(e => e.name), old.finished, t.ready, t.finished])
          .then(([name]) => result = [first, second, name, calls.join(''),
              root.activeViewTransition === null, document.activeViewTransition === null].join(','));
    "#);
    assert_eq!(r, "true,true,AbortError,12,true,true");
}

#[test]
fn scoped_capture_skips_a_removed_scope_and_its_descendant() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const box = document.getElementById('a');
        const inner = document.getElementById('b');
        box.appendChild(inner);
        const outer = box.startViewTransition();
        const nested = inner.startViewTransition();
        box.remove();
        const reason = t => t.ready.then(() => 'ok', e => e.name);
        Promise.all([reason(nested), reason(outer), outer.finished, nested.finished])
          .then(([a,b]) => result = a + ',' + b);
    "#);
    assert_eq!(r, "InvalidStateError,InvalidStateError");
}

#[test]
fn scoped_capture_rechecks_eligibility_after_the_update_callback() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const node = document.getElementById('a');
        const t = node.startViewTransition(() => { node.style.display = 'none'; });
        Promise.all([t.ready.then(() => 'ok', e => e.name), t.finished])
          .then(([name]) => result = name);
    "#);
    assert_eq!(r, "InvalidStateError");
}

#[test]
fn scoped_capture_in_inactive_frame_preserves_types_and_settles() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const frame = document.createElement('iframe');
        document.body.appendChild(frame);
        const doc = frame.contentDocument;
        frame.remove();
        let calls = 0;
        const t = doc.startViewTransition({types: ['slide'], update: () => { ++calls; }});
        Promise.all([t.ready.then(() => 'ok', e => e.name), t.finished])
          .then(([name]) => result = [name, t.types.has('slide'), calls].join(','));
    "#);
    assert_eq!(r, "AbortError,true,1");
}

#[test]
fn scoped_capture_keeps_callbacks_in_creation_order_for_overlapping_roots() {
    let (e, mut page) = load(PAGE);
    let r = run(&e, &mut page, r#"
        const box = document.getElementById('a');
        const inner = document.getElementById('b');
        box.appendChild(inner);
        const log = [];
        const group = [document, inner, box].map((root, n) =>
            root.startViewTransition(() => { log.push(n); }));
        Promise.all(group.map(t => t.ready)).then(
            () => { result = log.join(''); for (const t of group) t.skipTransition(); },
            e => { result = e.name; });
    "#);
    assert_eq!(r, "012");
}
