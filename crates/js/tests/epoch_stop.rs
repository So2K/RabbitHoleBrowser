//! The prototype epoch stops at its maximum instead of wrapping, and no
//! cache is filled against it there. The test sets the process-wide counter
//! by hand, so it lives in a binary of its own and runs as one test.

use rabbithole_js::shape::{bump_proto_epoch, proto_epoch, set_proto_epoch_for_tests, PROTO_EPOCH_OFF};
use rabbithole_js::Realm;

fn run(r: &mut Realm, src: &str) -> String {
    match r.eval(src, "t.js") {
        Ok(v) => r.to_string(v).map(|s| s.to_rust_string()).unwrap_or_else(|_| "tostring error".into()),
        Err(_) => "threw".into(),
    }
}

const SETUP: &str = r#"
var p3 = { a: 1 }; var p2 = Object.create(p3); var p1 = Object.create(p2); var o = Object.create(p1);
function rd(x) { return x.a; }
var gv = 1;
function gget() { return gv; }
function gset(v) { gv = v; }
function absent(x) { return x.nothere; }
function addb(x, v) { x.b = v; return x.b; }
"#;

/// Warm every cache kind, then change the things they depend on while the
/// epoch runs out; every answer must follow the change.
fn scenario(jit: Option<u32>) {
    let mut r = Realm::new();
    match jit {
        Some(t) => r.set_jit(true, t),
        None => r.set_jit(false, 0),
    }
    run(&mut r, SETUP);
    set_proto_epoch_for_tests(PROTO_EPOCH_OFF - 2);
    // Fill: deep prototype read (IC_PROTO_DEEP), absent key, deep add, global read and store.
    run(&mut r, "for (var i = 0; i < 200; i++) { rd(o); absent(o); gget(); gset(i); addb({}, i); }");
    assert!(proto_epoch() < PROTO_EPOCH_OFF);
    // Run the epoch out: the counter stops at the limit.
    run(&mut r, "p3.tmp = 1; delete p3.tmp; p3.tmp = 2; delete p3.tmp; p3.tmp = 3; delete p3.tmp;");
    assert_eq!(proto_epoch(), PROTO_EPOCH_OFF);
    // Caches filled before the limit miss now.
    assert_eq!(run(&mut r, "p3.a = 2; rd(o)"), "2");
    assert_eq!(run(&mut r, "p2.a = 5; rd(o)"), "5", "a key added in the chain is seen");
    assert_eq!(run(&mut r, "delete p2.a; rd(o)"), "2");
    assert_eq!(run(&mut r, "p3.nothere = 9; absent(o)"), "9", "an absent key that appeared");
    assert_eq!(run(&mut r, "var q = Object.create(p1); addb(q, 4); Object.getOwnPropertyNames(q).join()"), "b");
    // The global: move its storage, then read and write through the old sites.
    assert_eq!(run(&mut r, "gset(7); gget()"), "7");
    assert_eq!(run(&mut r, "for (var i = 0; i < 400; i++) globalThis['n' + i] = i; gset(8); gget()"), "8");
    assert_eq!(run(&mut r, "globalThis.gv = 9; gget()"), "9");
    // Nothing is cached at the limit: the same holds after fresh fills.
    for _ in 0..300 {
        run(&mut r, "rd(o); absent(o); gget(); gset(1);");
    }
    assert_eq!(proto_epoch(), PROTO_EPOCH_OFF);
    assert_eq!(run(&mut r, "p2.a = 11; rd(o)"), "11");
    assert_eq!(run(&mut r, "globalThis.gv = 12; for (var i = 0; i < 400; i++) delete globalThis['n' + i]; gget()"), "12");
    assert_eq!(proto_epoch(), PROTO_EPOCH_OFF);
}

#[test]
fn epoch_stops_at_its_maximum() {
    // The counter itself.
    set_proto_epoch_for_tests(PROTO_EPOCH_OFF - 2);
    for _ in 0..5 {
        bump_proto_epoch();
    }
    assert_eq!(proto_epoch(), PROTO_EPOCH_OFF, "the counter must not wrap");

    // Threads racing at the limit cannot carry it past.
    set_proto_epoch_for_tests(PROTO_EPOCH_OFF - 1);
    let threads: Vec<_> = (0..4).map(|_| std::thread::spawn(|| (0..20_000).for_each(|_| bump_proto_epoch()))).collect();
    for t in threads {
        t.join().unwrap();
    }
    assert_eq!(proto_epoch(), PROTO_EPOCH_OFF);

    // Caches around the limit, interpreter first, then native code.
    scenario(None);
    #[cfg(feature = "jit")]
    {
        scenario(Some(0));
        scenario(Some(2));
    }
}
