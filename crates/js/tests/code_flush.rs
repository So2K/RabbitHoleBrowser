//! Cold compiled code goes back to its lazy function (`Realm::flush_cold_code`)
//! and recompiles on its next call, with every observable behaviour intact.

use rabbithole_js::Realm;

fn run(r: &mut Realm, src: &str) -> String {
    match r.eval(src, "t.js") {
        Ok(v) => r.to_string(v).map(|s| s.to_rust_string()).unwrap_or_else(|_| "tostring error".into()),
        Err(_) => "threw".into(),
    }
}

const SRC: &str = r#"
var counter = (function () { var n = 0; return function inc(d) { n += d; return n; }; })();
function plain(a, b) { var s = 0; for (var i = 0; i < 10; i++) s += a * b + i; return s; }
function* gen() { var i = 0; while (i < 5) yield i++; }
async function afn(x) { await null; return x * 2; }
function tag(s) { return s; }
function site() { return tag`a${1}b`; }
class K { constructor(v) { this.v = v; } get dbl() { return this.v * 2; } static make(v) { return new K(v); } }
var lateGen = gen();
lateGen.next();
var asyncResult = 'pending';
var pend = afn(21).then(function (v) { asyncResult = v; });
var firstSite = site();
function all() {
  return [counter(1), plain(2, 3), K.make(4).dbl, site() === firstSite, typeof plain.toString(), plain.length, plain.name].join(',');
}
"#;

#[test]
fn cold_code_is_flushed_and_recompiles() {
    if std::env::var_os("RH_NO_FLUSH").is_some() || std::env::var_os("RH_EAGER_COMPILE").is_some() {
        return;
    }
    // RH_FLUSH_STRESS flushes at every collection whatever the age, so the
    // age expectations below do not hold there (the results still must).
    let stress = std::env::var_os("RH_FLUSH_STRESS").is_some();
    // With RABBITHOLE_JIT_THRESHOLD set (0 in the stress runs) every function
    // has native code at once, which the normal rule never flushes.
    let eager_jit = std::env::var_os("RABBITHOLE_JIT_THRESHOLD").is_some();
    let mut r = Realm::new();
    r.eval(SRC, "t.js").unwrap();
    assert_eq!(run(&mut r, "all()"), "1,105,8,true,string,2,plain");
    // Too recent: nothing is cold yet.
    if !stress {
        assert_eq!(r.flush_cold_code(), 0);
    }
    for _ in 0..3 {
        r.gc();
    }
    let flushed = r.flush_cold_code();
    if !stress && !eager_jit {
        assert!(flushed > 0, "cold closures went back to their lazy functions");
    }
    let census = r.heap_census();
    assert!(census.code.stubs > 0);
    // Everything still works, and recompiles on demand.
    assert_eq!(run(&mut r, "all()"), "2,105,8,true,string,2,plain");
    // Suspended generators and async functions keep running.
    assert_eq!(run(&mut r, "lateGen.next().value + ',' + lateGen.next().value"), "1,2");
    // A function that runs is not cold again right away.
    if !stress {
        assert_eq!(r.flush_cold_code(), 0);
    }
    // And again, several rounds, with calls in between.
    for round in 0..4 {
        for _ in 0..3 {
            r.gc();
        }
        r.flush_cold_code();
        assert_eq!(run(&mut r, "all()"), format!("{},105,8,true,string,2,plain", 3 + round));
    }
}

#[test]
fn flush_while_hot_code_runs_between_collections() {
    if std::env::var_os("RH_NO_FLUSH").is_some() {
        return;
    }
    let mut r = Realm::new();
    r.eval("function hot(x) { return x + 1; } function cold(x) { return x * 3; } var t = 0;", "t.js").unwrap();
    assert_eq!(run(&mut r, "hot(1) + cold(1)"), "5");
    for _ in 0..6 {
        // `hot` runs between collections; `cold` does not.
        r.gc();
        assert_eq!(run(&mut r, "t += hot(t); t"), run(&mut r, "t"));
        r.flush_cold_code();
    }
    assert_eq!(run(&mut r, "cold(5)"), "15");
}

/// Rough cost of recompiling flushed functions:
/// `cargo test --release -p rabbithole-js --test code_flush recompile_cost -- --ignored --nocapture`
/// (run again with `RH_NO_FLUSH=1` for the calls without a flush).
#[test]
#[ignore]
fn recompile_cost() {
    let mut r = Realm::new();
    let mut src = String::from("var fs = [];\n");
    for i in 0..2000 {
        src.push_str(&format!(
            "fs.push(function f{i}(a, b) {{ var s = 0; for (var k = 0; k < 3; k++) {{ s += a * k + b; if (s > {i}) s -= 1; }} var o = {{ x: s, y: [a, b, s] }}; return o.x + o.y.length; }});\n"
        ));
    }
    r.eval(&src, "t.js").unwrap();
    let call_all = |r: &mut Realm| {
        let t = std::time::Instant::now();
        r.eval("var t = 0; for (var i = 0; i < fs.length; i++) t += fs[i](i, 2); t", "t.js").unwrap();
        t.elapsed().as_secs_f64() * 1000.0
    };
    let first = call_all(&mut r);
    let warm = call_all(&mut r);
    for _ in 0..3 {
        r.gc();
    }
    let flushed = r.flush_cold_code();
    let after = call_all(&mut r);
    eprintln!("functions=2000 first_call={first:.2}ms warm={warm:.2}ms flushed={flushed} call_after_flush={after:.2}ms recompile_per_function={:.4}ms", (after - warm) / 2000.0);
}
