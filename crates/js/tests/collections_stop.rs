//! The collection count that call caches compare stops at its maximum
//! instead of wrapping, and no call cache is filled there.

use rabbithole_js::Realm;

fn run(r: &mut Realm, src: &str) -> String {
    match r.eval(src, "t.js") {
        Ok(v) => r.to_string(v).map(|s| s.to_rust_string()).unwrap_or_else(|_| "tostring error".into()),
        Err(_) => "threw".into(),
    }
}

fn scenario(jit: Option<u32>) {
    let mut r = Realm::new();
    match jit {
        Some(t) => r.set_jit(true, t),
        None => r.set_jit(false, 0),
    }
    run(&mut r, "var f = function () { return 1; }; function h() { return f(); }");
    r.heap.collections = u32::MAX - 2;
    // Call caches are filled below the limit...
    assert_eq!(run(&mut r, "var s = 0; for (var i = 0; i < 300; i++) s += h(); s"), "300");
    // ...the count runs out and stops...
    for _ in 0..4 {
        r.gc();
    }
    assert_eq!(r.heap.collections, u32::MAX, "the count must not wrap");
    // ...and replacing the callee (its slot may be reused) is always seen.
    for round in 0..50 {
        run(&mut r, &format!("f = function () {{ return {round} + 2; }};"));
        assert_eq!(run(&mut r, "h()"), format!("{}", round + 2));
        run(&mut r, "for (var i = 0; i < 50; i++) h();");
        r.gc();
        assert_eq!(r.heap.collections, u32::MAX);
    }
}

#[test]
fn collection_count_stops_at_its_maximum() {
    scenario(None);
    #[cfg(feature = "jit")]
    {
        scenario(Some(0));
        scenario(Some(2));
    }
}
