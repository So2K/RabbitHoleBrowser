//! Built-ins that call back into script let the collector run while the callback does (they are `gc_safe`):
//! the same programs give the same results with the collector off, collecting at every safe point (full
//! and incremental), and with a full collection forced where the built-in holds values in Rust
//! (`Realm::test_collect_here` points 6 and up); with the baseline compiler too.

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
    let r = realm.eval(src, "callback_gc.js");
    realm.run_jobs();
    let head = match r {
        Ok(v) => format!("ok {}", realm.to_string(v).map(|s| s.to_rust_string()).unwrap_or_default()),
        Err(e) => format!("error {}", realm.error_to_string(&e)),
    };
    let console = out.borrow().clone();
    format!("{head}\n{console}")
}

/// `point`: the hook point that must really see a collection (a built-in that blocks the collector
/// above it would let the test pass while testing nothing).
fn same(src: &str, point: usize) {
    let plain = run(src, 0, false, None);
    assert!(plain.starts_with("ok"), "the program itself fails:\n{plain}");
    for (stress, label) in [(GC_STRESS_FULL, "full"), (GC_STRESS_INCREMENTAL, "incremental")] {
        assert_eq!(run(src, stress, true, None), plain, "{label} stress differs for:\n{src}");
        if stress == GC_STRESS_FULL {
            let made = HOOK_COLLECTS.with(|c| c.get());
            assert!(made[point] > 0, "{label} stress: no collection at point {point} ({made:?}); the built-in blocks the collector:\n{src}");
        }
        #[cfg(feature = "jit")]
        for t in [0, 3] {
            assert_eq!(run(src, stress, true, Some(t)), plain, "{label} stress with the baseline compiler (threshold {t}) differs for:\n{src}");
        }
    }
}

#[test]
fn map_and_set_for_each_survive_callbacks_that_allocate_and_mutate() {
    same(
        r#"
        var out = [];
        var m = new Map(), s = new Set();
        for (var i = 0; i < 40; i++) { m.set({ k: i }, [i, 'v' + i]); s.add({ s: i }); }
        var seen = 0;
        m.forEach(function (v, k, map) {
          var junk = [];
          for (var q = 0; q < 200; q++) junk.push({ q: q, a: [q] });
          seen += v[0] + k.k + junk[9].q;
          if (k.k === 5) map.delete(k);
          if (k.k === 7) map.set({ k: 100 }, ['late', 'x']);
          if (k.k === 9) map.clear();
        });
        out.push('map ' + seen + ' ' + m.size);
        var total = 0;
        s.forEach(function (v, k, set) {
          var g = []; for (var q = 0; q < 200; q++) g.push([q, v.s]);
          total += g.length + v.s;
          if (v.s % 10 === 3) set.delete(v);
          if (v.s === 12) set.add({ s: 500 });
        });
        out.push('set ' + total + ' ' + s.size);
        // A thrown error from the callback leaves the iteration state sane.
        var m2 = new Map([[1, { a: 1 }], [2, { a: 2 }]]);
        try { m2.forEach(function (v) { var j = []; for (var q = 0; q < 300; q++) j.push({ q: q }); if (v.a === 1) throw new Error('stop' + j.length); }); } catch (e) { out.push(e.message); }
        m2.set(3, { a: 3 }); m2.delete(1);
        out.push([...m2.keys()].join());
        console.log(out.join('|'));
        "done"
        "#,
        6,
    );
}
