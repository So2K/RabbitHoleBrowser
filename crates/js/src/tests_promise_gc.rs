//! The Promise constructor lets the collector run while its executor runs
//! (`promise_ctor` is `gc_safe`): the same programs give the same results
//! with the collector off, collecting at every safe point (full and
//! incremental), and with a full collection forced between the executor's
//! exit and the constructor's return (`Realm::test_collect_here`); with
//! the baseline compiler too.

use crate::realm::{Realm, GC_STRESS_FULL, GC_STRESS_INCREMENTAL, HOOK_COLLECTS};
use std::cell::RefCell;
use std::rc::Rc;

/// Result of the script and its console output, in one string.
fn run(src: &str, stress: u8, gc: bool, jit: Option<u32>) -> String {
    HOOK_COLLECTS.with(|c| c.set([0; 16]));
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
    let r = realm.eval(src, "promise_gc.js");
    realm.run_jobs();
    let head = match r {
        Ok(v) => format!("ok {}", realm.to_string(v).map(|s| s.to_rust_string()).unwrap_or_default()),
        Err(e) => format!("error {}", realm.error_to_string(&e)),
    };
    let console = out.borrow().clone();
    format!("{head}\n{console}")
}

/// The expected output comes from a run with the collector off; every other
/// mode must agree with it.
///
/// `reach` says which collection points of `promise_ctor` the program must
/// really make collections at (entry, promise rooted, after a throw, after
/// the executor's exit): a point that could silently do nothing (a native
/// that blocks the collector above it) would test nothing.
fn same(src: &str, reach: [bool; 4]) {
    let plain = run(src, 0, false, None);
    assert!(plain.starts_with("ok"), "the program itself fails:\n{plain}");
    for (stress, label) in [(GC_STRESS_FULL, "full"), (GC_STRESS_INCREMENTAL, "incremental")] {
        assert_eq!(run(src, stress, true, None), plain, "{label} stress differs for:\n{src}");
        let made = HOOK_COLLECTS.with(|c| c.get());
        for i in 0..4 {
            assert!(!reach[i] || made[i] > 0, "{label} stress: no collection at point {i} ({made:?}) for:\n{src}");
        }
        #[cfg(feature = "jit")]
        for t in [0, 3] {
            assert_eq!(run(src, stress, true, Some(t)), plain, "{label} stress with the baseline compiler (threshold {t}) differs for:\n{src}");
        }
    }
    // Not stressed, but the collector on and a low trigger: the cycles that
    // start by themselves while executors allocate.
    let mut realm = Realm::new();
    realm.gc_threshold = 500;
    let _ = realm.eval(src, "promise_gc.js");
    realm.run_jobs();
}

#[test]
fn executor_that_allocates_keeps_some_and_settles_later() {
    same(
        r#"
        var kept = [], later = [], out = [];
        for (var i = 0; i < 24; i++) {
          (function (i) {
            new Promise(function (res, rej) {
              var junk = [];
              for (var k = 0; k < 400; k++) junk.push({ k: k, a: [k, i] });
              kept.push(junk[i]);
              if (i % 3 === 0) throw new Error('e' + i);
              else if (i % 3 === 1) res(junk[7].a[1]);
              else later.push(res);
            }).then(function (v) { out.push('ok' + v); }, function (e) { out.push(e.message); });
          })(i);
        }
        // Resolution functions stored outside and called after more garbage.
        for (var j = 0; j < 40; j++) { var g = { j: j, a: [j] }; }
        later.forEach(function (res, n) { res('late' + n); });
        Promise.resolve().then(function () { return 1; }).then(function () { console.log(out.slice().sort().join(',') + ' ' + kept.length + ' ' + kept[5].k); });
        "done"
        "#,
        [true, true, true, true],
    );
}

#[test]
fn nested_executors_five_deep_and_throwing_after_allocating() {
    same(
        r#"
        var out = [];
        function nest(d) {
          return new Promise(function (res, rej) {
            var junk = [];
            for (var k = 0; k < 300; k++) junk.push({ k: k, d: [d] });
            if (d > 0) nest(d - 1).then(function (v) { res(v + junk.length); }, rej);
            else res(junk.length);
            if (d === 2) { for (var k2 = 0; k2 < 300; k2++) junk.push([k2]); }
          });
        }
        function thrower(d) {
          return new Promise(function () {
            var junk = [];
            for (var k = 0; k < 500; k++) junk.push({ k: k });
            if (d > 0) { try { thrower(d - 1).catch(function (e) { out.push('inner ' + e.message); }); } catch (x) {} }
            throw new Error('boom' + d + ':' + junk.length);
          });
        }
        nest(5).then(function (v) { console.log('nested ' + v); });
        thrower(4).catch(function (e) { console.log('thrown ' + e.message); });
        Promise.resolve().then(function () {}).then(function () {}).then(function () { console.log(out.sort().join('|')); });
        "ok"
        "#,
        [true, true, true, true],
    );
}

#[test]
fn subclass_reflect_construct_and_thenable_resolution() {
    same(
        r#"
        function churn(n) { var a = []; for (var i = 0; i < n; i++) a.push({ i: i, b: [i] }); return a.length; }
        class P extends Promise {
          constructor(ex) { super(function (res, rej) { churn(300); ex(res, rej); }); this.tag = churn(50); }
        }
        var thenable = { get then() { churn(400); return function (f) { churn(200); f(9); }; } };
        var other = Reflect.construct(Promise, [function (res) { churn(300); res(5); }], P);
        var results = [];
        new P(function (res) { res(thenable); }).then(function (v) { results.push('thenable ' + v); });
        P.resolve(3).then(function (v) { results.push('subclass ' + v + ' ' + (P.resolve(3) instanceof P)); });
        other.then(function (v) { results.push('reflect ' + v + ' ' + (other instanceof P) + ' ' + other.tag); });
        new Promise(function (res) { res(new Promise(function (r2) { churn(500); r2('inner'); })); }).then(function (v) { results.push(v); });
        Promise.all([new P(function (r) { churn(100); r(1); }), new Promise(function (r) { churn(100); r(2); })]).then(function (v) { results.push('all ' + v); });
        Promise.resolve().then(function () {}).then(function () {}).then(function () {}).then(function () { console.log(results.sort().join(';')); });
        "queued"
        "#,
        [true, true, false, true],
    );
}

#[test]
fn large_executor_allocates_many_objects_and_keeps_some() {
    same(
        r#"
        var keep = [];
        var p = new Promise(function (res) {
          for (var round = 0; round < 12; round++) {
            var junk = [];
            for (var i = 0; i < 4000; i++) junk.push({ a: i, b: [i, i + 1] });
            if (round % 4 === 0) keep.push(junk);
          }
          res(keep.length);
        });
        p.then(function (n) { console.log('kept ' + n + ' ' + keep[1][3999].a + ' ' + keep[2].length); });
        "sync"
        "#,
        [true, true, false, true],
    );
}

#[test]
fn promises_made_under_collector_safe_natives_and_inside_blocking_ones() {
    same(
        r#"
        function churn(n) { var a = []; for (var i = 0; i < n; i++) a.push({ i: i, b: [i] }); return a.length; }
        var out = [];
        // Under Array forEach / map callbacks (collector-safe natives).
        [1, 2, 3].forEach(function (x) {
          new Promise(function (res) { churn(300); res(x); }).then(function (v) { out.push('fe' + v); });
        });
        var mapped = [4, 5].map(function (x) {
          return new Promise(function (res, rej) { churn(300); if (x === 5) rej(new Error('five')); else res(x); });
        });
        mapped[0].then(function (v) { out.push('map' + v); });
        mapped[1].catch(function (e) { out.push(e.message); });
        // In a generator resumed by next().
        function* gen() {
          for (var i = 0; i < 3; i++) {
            yield new Promise(function (res) { churn(200); res('g' + i); });
          }
        }
        var g = gen(), r;
        while (!(r = g.next()).done) r.value.then(function (v) { out.push(v); });
        // In Map / Set forEach callbacks (natives that still keep the collector out).
        new Map([[1, 'a'], [2, 'b']]).forEach(function (v, k) {
          new Promise(function (res) { churn(300); res(v + k); }).then(function (x) { out.push('map ' + x); });
        });
        new Set([7, 8]).forEach(function (v) {
          new Promise(function (res) { churn(300); res(v); }).then(function (x) { out.push('set ' + x); });
        });
        // A promise made inside a then callback inside an executor.
        new Promise(function (res) {
          churn(300);
          Promise.resolve(1).then(function () { return new Promise(function (r2) { churn(300); r2('nested'); }); }).then(res);
        }).then(function (v) { out.push(v); });
        Promise.resolve().then(function () {}).then(function () {}).then(function () {}).then(function () { console.log(out.sort().join(',')); });
        "queued"
        "#,
        [true, true, false, true],
    );
}
