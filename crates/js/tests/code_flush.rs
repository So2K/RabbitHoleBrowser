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

#[test]
fn template_identity_survives_closure_death() {
    if std::env::var_os("RH_EAGER_COMPILE").is_some() {
        return;
    }
    let mut r = Realm::new();
    r.eval("function tag(s){return s} function outer(){return (()=>tag`a${1}b`)()} var first=outer();", "t.js").unwrap();
    for i in 0..50 {
        // The arrow of `outer` died with the call: its code may be freed.
        r.gc();
        r.eval(&format!("var other{i}=(()=>tag`x{i}${{1}}y`)();"), "t.js").unwrap();
        assert_eq!(run(&mut r, "String(outer()===first)"), "true", "round {i}");
        assert_eq!(run(&mut r, &format!("other{i}[0]")), format!("x{i}"), "round {i}");
    }
}

#[test]
fn shared_lazy_function_and_its_code_free_together() {
    use rabbithole_js::bytecode::FunctionCode;
    if std::env::var_os("RH_EAGER_COMPILE").is_some() {
        return;
    }
    let mut r = Realm::new();
    let script = r.compile("(function () { return 1; })", "s.js", false).unwrap();
    let stub = std::rc::Rc::downgrade(&script.functions[0]);
    assert!(script.functions[0].lazy.is_some(), "a lazy function");
    let copy = FunctionCode::fresh_copy(&script);
    let compiled = rabbithole_js::compiler::compile_lazy(&copy.functions[0]).unwrap();
    drop((script, copy, compiled));
    assert!(stub.upgrade().is_none(), "the shared function was freed with its code");
}

#[test]
fn template_identity_survives_flush_of_enclosing_functions() {
    if std::env::var_os("RH_EAGER_COMPILE").is_some() || std::env::var_os("RH_NO_FLUSH").is_some() {
        return;
    }
    let stress = std::env::var_os("RH_FLUSH_STRESS").is_some();
    let eager_jit = std::env::var_os("RABBITHOLE_JIT_THRESHOLD").is_some();
    let mut r = Realm::new();
    r.eval(
        "function tag(s){return s}
         function outer(i){ return (() => tag`a${i}`)(); }
         function outer2(i){ return (() => (() => tag`b${i}`)())(); }
         var first = outer(1), first2 = outer2(1);",
        "t.js",
    )
    .unwrap();
    for round in 0..4 {
        for _ in 0..3 {
            r.gc();
        }
        let before = r.heap_census().code.compiled;
        let flushed = r.flush_cold_code();
        if !stress && !eager_jit {
            // `outer` and `outer2` themselves went cold: their code is gone.
            assert!(flushed > 0, "round {round}: the enclosing functions were flushed");
            assert!(r.heap_census().code.compiled < before, "round {round}: compiled code was freed");
        }
        assert_eq!(run(&mut r, "String(outer(1) === first)"), "true", "round {round}");
        assert_eq!(run(&mut r, "String(outer2(1) === first2)"), "true", "round {round}");
        assert_eq!(run(&mut r, "String(first[0] + first2[0])"), "ab", "round {round}");
    }
}

#[test]
fn template_sites_of_different_functions_never_collide() {
    let mut r = Realm::new();
    r.eval(
        "function tag(s){return s}
         class A { x = tag`fa`; y = tag`fb`; static z = tag`fc`; constructor(){ this.c = tag`ctor`; } }
         function d(p = tag`dp`){ return [p, tag`body`]; }
         var nest = () => () => tag`n1`;
         function two(){ return [tag`p1`, tag`p2`]; }
         var a = new A();
         var out = [a.x[0], a.y[0], A.z[0], a.c[0], d()[0][0], d()[1][0], nest()()[0], two()[0][0], two()[1][0]].join(',');
         var ev1 = eval('tag`ev`'), ev2 = eval('tag`ev`');
         var nf1 = new Function('t', 'return t`nf`')(tag), nf2 = new Function('t', 'return t`nf`')(tag);",
        "t.js",
    )
    .unwrap();
    assert_eq!(run(&mut r, "out"), "fa,fb,fc,ctor,dp,body,n1,p1,p2");
    // Two evaluations of the same text are two parses: two template objects.
    assert_eq!(run(&mut r, "String(ev1 === ev2) + String(nf1 === nf2) + ev1[0] + nf1[0]"), "falsefalseevnf");
    for round in 0..3 {
        for _ in 0..3 {
            r.gc();
        }
        r.flush_cold_code();
        assert_eq!(run(&mut r, "[new A().x === a.x, new A().c === a.c, d()[0] === d()[0], d()[1] === d()[1], nest()() === nest()(), two()[0] === two()[0], two()[0] === two()[1]].join()"), "true,true,true,true,true,true,false", "round {round}");
        assert_eq!(run(&mut r, "[a.x[0], a.y[0], A.z[0], d()[0][0], d()[1][0], nest()()[0]].join(',')"), "fa,fb,fc,dp,body,n1", "round {round}");
    }
}

#[test]
fn separate_loads_of_a_cached_script_have_separate_templates() {
    let mut src = String::from("globalThis.arrs = globalThis.arrs || []; function tag(s){return s} function site(){ return tag`s`; } arrs.push(site());\n");
    while src.len() < 20_000 {
        src.push_str("// padding so that the script is large enough to be cached\n");
    }
    let mut r = Realm::new();
    let copies = Realm::script_cache_copies();
    r.eval(&src, "same.js").unwrap();
    r.eval(&src, "same.js").unwrap();
    r.eval(&src, "same.js").unwrap();
    assert!(Realm::script_cache_copies() >= copies + 2, "the later loads are fresh copies of cached code");
    assert_eq!(run(&mut r, "String(arrs.length) + String(arrs[0] === arrs[1]) + String(arrs[1] === arrs[2]) + String(arrs[0] === arrs[2])"), "3falsefalsefalse");
    // The second load keeps its own object across calls (and the first its own).
    assert_eq!(run(&mut r, "String(site() === arrs[2]) + String(site() === site())"), "truetrue");
}

#[test]
fn template_sites_are_released_with_their_sources() {
    let mut r = Realm::new();
    r.eval("function tag(s){return s}", "t.js").unwrap();
    r.gc();
    let (objects, _, _) = r.heap_report();
    for i in 0..600 {
        // Every eval is its own parse with its own site.
        r.eval(&format!("eval('tag`site{i}`')"), "t.js").unwrap();
        if i % 100 == 99 {
            r.gc();
        }
    }
    r.gc();
    assert!(r.template_cache_len() < 20, "sites of dead sources were forgotten: {}", r.template_cache_len());
    let (after, _, _) = r.heap_report();
    assert!(after < objects + 200, "their arrays were collected: {objects} -> {after}");
}
