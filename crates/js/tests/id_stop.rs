//! Shape and dictionary ids stop at their maximum instead of wrapping, and
//! nothing is cached once they have: layouts that share the last id never
//! pass for a layout a cache was filled for. The counter is set by hand, so
//! this lives in a binary of its own and runs as one test.

use rabbithole_js::shape::{ids_exhausted, set_next_id_for_tests};
use rabbithole_js::Realm;

fn run(r: &mut Realm, src: &str) -> String {
    match r.eval(src, "t.js") {
        Ok(v) => r.to_string(v).map(|s| s.to_rust_string()).unwrap_or_else(|_| "tostring error".into()),
        Err(_) => "threw".into(),
    }
}

/// Fill the load and store sites for layout `{x, y}`, let the ids run out,
/// then make many layouts (with the wrapped counter they would reuse the
/// first layout's id) and run the sites through every one of them.
fn scenario(jit: Option<u32>) {
    set_next_id_for_tests(3);
    let mut r = Realm::new();
    match jit {
        Some(t) => r.set_jit(true, t),
        None => r.set_jit(false, 0),
    }
    run(&mut r, "function rxA(o) { return o.x; } function wxA(o, v) { o.x = v; } var a1 = { x: 1, y: 2 };");
    run(&mut r, "for (var i = 0; i < 100; i++) { rxA(a1); wxA(a1, i); }");
    let id_a = {
        let v = r.eval("a1", "t.js").unwrap();
        r.obj(v.as_object().unwrap()).props.shape_id()
    };
    assert!(id_a < 1_000_000 && !ids_exhausted());
    // Run the ids out: later layouts share the last one, and a counter that
    // wrapped would hand out `id_a` again after `id_a` more layouts.
    set_next_id_for_tests(u32::MAX - 5);
    let n = id_a + 100;
    let src = format!(
        "var bad = 0; for (var i = 0; i < {n}; i++) {{ var o = {{}}; o['k' + i] = i; rxA(a1); if (rxA(o) !== undefined) bad++; wxA(a1, 5); wxA(o, 99); if (o.x !== 99 || o['k' + i] !== i) bad++; }} bad"
    );
    assert_eq!(run(&mut r, &src), "0", "no load or store may land on another layout's slot");
    assert!(ids_exhausted());
    // Two different layouts with the last id, through sites filled before.
    assert_eq!(run(&mut r, "var b1 = { zq: 1, x: 2 }, b2 = { x: 3, zr: 4 }; [rxA(a1), rxA(b1), rxA(b2)].join()"), "5,2,3");
    assert_eq!(run(&mut r, "wxA(b1, 7); wxA(b2, 8); [b1.zq, b1.x, b2.x, b2.zr].join()"), "1,7,8,4");
    // Accessor and non-writable slots under the shared id.
    assert_eq!(
        run(&mut r, "var c1 = { get x() { return 'g'; }, w: 1 }, c2 = Object.freeze({ x: 'f', w: 2 }); wxA(c2, 'no'); [rxA(c1), rxA(c2), rxA(a1)].join()"),
        "g,f,5"
    );
}

#[test]
fn ids_stop_at_their_maximum() {
    scenario(None);
    #[cfg(feature = "jit")]
    {
        scenario(Some(0));
        scenario(Some(2));
    }
}
