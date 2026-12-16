//! The continuation of an `await` lets the collector run (it is the native that resumes an async
//! function, and all that function's script runs inside it): the same programs give the same
//! results with the collector off, collecting at every safe point (full and incremental), and with
//! a full collection forced exactly where the step's result is held only by Rust
//! (`Realm::test_collect_here` points 4 and 5); with the baseline compiler too.

use crate::realm::{Realm, GC_STRESS_FULL, GC_STRESS_INCREMENTAL, HOOK_COLLECTS};
use std::cell::RefCell;
use std::rc::Rc;

fn run(src: &str, stress: u8, gc: bool, jit: Option<u32>) -> String {
    HOOK_COLLECTS.with(|c| c.set([0; 8]));
    let mut realm = Realm::new();
    realm.gc_enabled = gc;
    realm.gcx.stress = stress;
    #[cfg(feature = "jit")]
    match jit {
        Some(t) => realm.set_jit(true, t),
        None => realm.set_jit(false, 0),
    }
    #[cfg(not(feature = "jit"))]
    let _ = jit;
    let out = Rc::new(RefCell::new(String::new()));
    let o = out.clone();
    realm.set_console_sink(Box::new(move |_, msg| {
        o.borrow_mut().push_str(&msg);
        o.borrow_mut().push('\n');
    }));
    let r = realm.eval(src, "await_gc.js");
    realm.run_jobs();
    let head = match r {
        Ok(v) => format!("ok {}", realm.to_string(v).map(|s| s.to_rust_string()).unwrap_or_default()),
        Err(e) => format!("error {}", realm.error_to_string(&e)),
    };
    let console = out.borrow().clone();
    format!("{head}\n{console}")
}

/// `reach`: the hook points (4: the step returned, 5: it awaited or threw) that must really see a collection.
fn same(src: &str, reach: [bool; 2]) {
    let plain = run(src, 0, false, None);
    assert!(plain.starts_with("ok"), "the program itself fails:\n{plain}");
    for (stress, label) in [(GC_STRESS_FULL, "full"), (GC_STRESS_INCREMENTAL, "incremental")] {
        assert_eq!(run(src, stress, true, None), plain, "{label} stress differs for:\n{src}");
        let made = HOOK_COLLECTS.with(|c| c.get());
        if stress == GC_STRESS_FULL {
            for i in 0..2 {
                assert!(!reach[i] || made[4 + i] > 0, "{label} stress: no collection at point {} ({made:?}); the continuation blocks the collector:\n{src}", 4 + i);
            }
        }
        #[cfg(feature = "jit")]
        for t in [0, 3] {
            assert_eq!(run(src, stress, true, Some(t)), plain, "{label} stress with the baseline compiler (threshold {t}) differs for:\n{src}");
        }
    }
}

#[test]
fn async_functions_allocating_between_awaits_keep_what_they_hold() {
    same(
        r#"
        var out = [];
        async function work(n) {
          var keep = [];
          for (var round = 0; round < 6; round++) {
            var junk = [];
            for (var k = 0; k < 300; k++) junk.push({ k: k, a: [k, n] });
            keep.push(junk[n]);
            await null;
            var thenable = { then: function (res) { var g = []; for (var q = 0; q < 200; q++) g.push({ q: q }); res(junk.length + g.length); } };
            keep.push(await thenable);
          }
          return keep.length + ':' + keep[3].k;
        }
        Promise.all([work(1), work(2), work(3), work(4)]).then(function (r) { console.log(r.join(',')); });
        "done"
        "#,
        [true, true],
    );
}

#[test]
fn a_value_returned_or_thrown_by_an_async_function_survives_settling_it() {
    same(
        r#"
        var out = [];
        async function viaThenable(i) {
          await 0;
          // The returned thenable's `then` is read by the promise resolution, which can run script and
          // collect: the object is held only by the step result at that moment.
          return { get then() { var g = []; for (var q = 0; q < 300; q++) g.push([q, i]); return function (res) { res('t' + i + ':' + g.length); }; } };
        }
        async function throws(i) { await 0; var junk = []; for (var k = 0; k < 200; k++) junk.push({ k: k }); throw new Error('boom' + i + ':' + junk.length); }
        async function awaitsGetter(i) {
          await 1;
          // Awaiting an object whose `constructor` is a getter that allocates: promise_resolve reads it.
          var o = { get constructor() { var g = []; for (var q = 0; q < 300; q++) g.push({ q: q }); return Promise; } };
          return await o;
        }
        var results = [];
        for (var i = 0; i < 5; i++) {
          viaThenable(i).then(function (v) { results.push(v); });
          throws(i).catch(function (e) { results.push(e.message); });
          awaitsGetter(i).then(function (v) { results.push(typeof v); });
        }
        Promise.resolve().then(function () { return 0; }).then(function () { return 0; }).then(function () { return 0; }).then(function () { results.sort(); console.log(results.join('|')); });
        "done"
        "#,
        [true, true],
    );
}
