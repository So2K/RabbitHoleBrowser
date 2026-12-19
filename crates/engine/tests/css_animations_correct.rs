//! CSS Animations / Transitions correctness: discrete `display`,
//! `vertical-align` from `baseline`, event constructors, inherited and
//! `currentcolor` values that must not start transitions of their own.

use rabbithole_engine::net::Url;
use rabbithole_engine::{Engine, Page, Viewport};

fn engine() -> Engine {
    let mut e = Engine::new_bundled_fonts_only();
    e.scripting = true;
    e
}

fn load(engine: &mut Engine, html: &str) -> Page {
    let url = Url::parse("https://example.test/").unwrap();
    let mut page = engine.load_html(html, url, Viewport { width: 400.0, height: 300.0 });
    engine.settle_for_snapshot(&mut page, std::time::Duration::from_millis(50));
    page
}

fn logs(page: &mut Page) -> Vec<String> {
    page.take_console().into_iter().map(|(_, m)| m).collect()
}

#[test]
fn display_animates_discretely_and_none_flips_inside_the_range() {
    let mut e = engine();
    let mut p = load(
        &mut e,
        "<!doctype html><div id=t style='display: block'></div><script>
        const t = document.getElementById('t');
        const out = [];
        const sample = (from, to) => {
            const a = t.animate([{ display: from }, { display: to }], { duration: 1000, fill: 'both' });
            a.pause();
            const row = [0, 0.1, 0.9, 1].map((p) => { a.currentTime = p * 1000; return getComputedStyle(t).display; });
            a.cancel();
            return row.join(',');
        };
        console.log(sample('block', 'none'));
        console.log(sample('none', 'block'));
        console.log(sample('inline', 'block'));
        </script>",
    );
    assert_eq!(logs(&mut p), vec!["block,block,block,none", "none,block,block,block", "inline,inline,block,block"]);
}

#[test]
fn vertical_align_baseline_interpolates_as_zero() {
    let mut e = engine();
    let mut p = load(
        &mut e,
        "<!doctype html><span id=t>x</span><script>
        const t = document.getElementById('t');
        const a = t.animate([{ verticalAlign: 'baseline' }, { verticalAlign: '100px' }], { duration: 1000, fill: 'both' });
        a.pause();
        a.currentTime = 300;
        console.log(getComputedStyle(t).verticalAlign);
        </script>",
    );
    assert_eq!(logs(&mut p), vec!["30px"]);
}

#[test]
fn animation_and_transition_events_follow_their_init_dictionaries() {
    let mut e = engine();
    let mut p = load(
        &mut e,
        "<!doctype html><script>
        const bad = (f) => { try { f(); return 'no throw'; } catch (e) { return e.constructor.name; } };
        console.log(bad(() => new AnimationEvent()), bad(() => new TransitionEvent()));
        const a = new AnimationEvent('x', { animationName: 5, elapsedTime: '2.5', pseudoElement: null });
        console.log(typeof a.animationName, a.animationName, a.elapsedTime, a.pseudoElement);
        console.log(bad(() => new AnimationEvent('x', { elapsedTime: NaN })), bad(() => new TransitionEvent('x', { elapsedTime: 'sample' })));
        console.log(AnimationEvent.length, TransitionEvent.length, new TransitionEvent('x').propertyName === '');
        </script>",
    );
    assert_eq!(logs(&mut p), vec!["TypeError TypeError", "string 5 2.5 null", "TypeError TypeError", "1 1 true"]);
}

#[test]
fn keyframes_rules_with_invalid_names_are_dropped() {
    let mut e = engine();
    let mut p = load(
        &mut e,
        "<!doctype html><style>
        @keyframes none { } @keyframes 12 { } @keyframes one two { } @keyframes \"\" { } @keyframes ok { } @keyframes \"quoted\" { }
        </style><script>
        console.log(document.styleSheets[0].cssRules.length, Array.from(document.styleSheets[0].cssRules).map((r) => r.name).join());
        </script>",
    );
    assert_eq!(logs(&mut p), vec!["2 ok,quoted"]);
}

#[test]
fn inherited_values_and_currentcolor_start_no_transition_of_their_own() {
    let mut e = engine();
    let mut p = load(
        &mut e,
        "<!doctype html><style>
        #p { color: red; border: 4px solid; padding-left: 0; transition: color 100s, padding-left 100s }
        #c { padding-left: inherit; transition: padding-left 100s }
        </style><div id=p><div id=c>x</div></div><script>
        const p = document.getElementById('p'), c = document.getElementById('c');
        const seen = [];
        for (const el of [p, c]) for (const ty of ['transitionrun']) el.addEventListener(ty, (e) => seen.push(el.id + ':' + e.propertyName));
        getComputedStyle(p).color; getComputedStyle(c).paddingLeft;
        p.style.color = 'blue';
        p.style.paddingLeft = '20px';
        getComputedStyle(p).color; getComputedStyle(c).paddingLeft;
        requestAnimationFrame(() => requestAnimationFrame(() => console.log(seen.sort().join())));
        </script>",
    );
    // The test reports after two animation frames. The snapshot budget
    // can elapse before the second callback on a slow machine.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut out = logs(&mut p);
    while out.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
        let _ = e.tick(&mut p);
        out = logs(&mut p);
    }
    assert_eq!(out, vec!["p:color,p:padding-left"], "{out:?}");
}

#[test]
fn integer_interpolation_preserves_adjacent_stacking_levels() {
    let mut e = engine();
    let mut page = load(
        &mut e,
        "<!doctype html><div id=t style='position:relative'></div><script>
        const t = document.getElementById('t');
        const a = t.animate([
            { zIndex: '2147483644', order: '-2147483645' },
            { zIndex: '2147483645', order: '-2147483644' }
        ], { duration: 1000, fill: 'both' });
        a.pause();
        for (const ms of [0, 490, 500, 1000]) {
            a.currentTime = ms;
            const s = getComputedStyle(t);
            console.log(s.zIndex, s.order);
        }
        </script>",
    );
    assert_eq!(logs(&mut page), vec![
        "2147483644 -2147483645",
        "2147483644 -2147483645",
        "2147483645 -2147483644",
        "2147483645 -2147483644",
    ]);
}

#[test]
fn calc_size_interpolation_preserves_percentage_bases_and_bounds_nested_substitution() {
    let mut e = engine();
    let mut page = load(
        &mut e,
        "<!doctype html><div style='height:400px'><div id=t><div style='height:80px'></div></div></div>
        <script>
        const t = document.getElementById('t');
        function sample(from, to) {
            const a = t.animate([{ height: from }, { height: to }], { duration: 1000, fill: 'both' });
            a.pause();
            const sizes = [250, 750].map(ms => {
                a.currentTime = ms;
                return getComputedStyle(t).height;
            });
            a.cancel();
            console.log(sizes.join(','));
        }
        // An explicit percentage basis is incompatible with intrinsic sizing.
        sample('calc-size(auto, size)', 'calc-size(50%, size)');
        sample('calc-size(calc-size(calc(25% + 10px), size * 2), size)', 'calc-size(min-content, size)');
        // Percentages inside the calculation have no such restriction.
        sample('calc-size(auto, size)', 'calc-size(any, 50%)');
        sample('calc-size(calc(25% + 10px), size * 2)', 'calc-size(50%, size)');
        let nested = 'auto';
        for (let i = 0; i < 20; i++) nested = 'calc-size(' + nested + ', size / 2 + size / 2)';
        sample(nested, 'calc-size(auto, size * 3)');
        </script>",
    );
    assert_eq!(logs(&mut page), vec![
        "80px,200px", "220px,80px", "110px,170px", "215px,205px", "80px,240px"
    ]);
}
