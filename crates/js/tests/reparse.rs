//! Lazy functions parsed in full are dropped and parsed again from the
//! source text on their first call: the result must be the same function.

use rabbithole_js::compiler::reparse_count;
use rabbithole_js::Realm;

fn run(r: &mut Realm, src: &str) -> String {
    match r.eval(src, "t.js") {
        Ok(v) => r.to_string(v).map(|s| s.to_rust_string()).unwrap_or_else(|_| "tostring error".into()),
        Err(e) => format!("threw {}", r.to_string(e).map(|s| s.to_rust_string()).unwrap_or_default()),
    }
}

const SRC: &str = r#"
function decl(a, b = 2) { return a + b; }
var expr = function named(x) { return x * 2; };
var asyn = async /* c */ function (x) { return x; };
var arrow = (a, b) => a + b;
var arrow2 = async x => { return x + 1; };
var viaIn = (function () { for (var f = (k) => (k in { a: 1 }), z = 0; z < 1; z++) { return f('a'); } })();
var obj = {
  m(x) { return x + 1; },
  get g() { return 7; },
  set s(v) { this._s = v; },
  async am() { return 1; },
  *gm() { yield 1; yield 2; },
  ['comp' + 1](q) { return q; },
  sup() { return super.toString === Object.prototype.toString; },
};
class A {
  constructor(v) { this.v = v; }
  static constructor() { return 'static ctor'; }
  static sm() { return this.name; }
  get dbl() { return this.v * 2; }
  m(a = (z) => z) { return a(this.v); }
  #p() { return 'p'; }
  callp() { return this.#p(); }
}
class B extends A { m2() { return super.m(); } static sm2() { return super.sm(); } }
function* g2() { var f = () => 5; yield f(); }
function outer() { 'use strict'; var inner = function () { return this === undefined; }; return inner(); }
var nested = function () { return function () { return (y) => y * 3; }; };
function all() {
  var o = Object.create(obj);
  o.s = 4;
  var b = new B(5);
  return [
    decl(1), expr(4), typeof asyn, arrow(1, 2), typeof arrow2, viaIn,
    obj.m(1), obj.g, o._s, typeof obj.am, [...obj.gm()].join('+'), obj.comp1(9), obj.sup(),
    A.constructor(), A.sm(), new A(3).dbl, new A(6).m(), new A(1).callp(),
    b.m2(), B.sm2(), g2().next().value, outer(), nested()()(2),
  ].join(',');
}
"#;

const EXPECT: &str = "3,8,function,3,function,true,2,7,4,function,1+2,9,true,static ctor,A,6,6,p,5,B,5,true,6";

fn expect_reparse() -> bool {
    std::env::var_os("RH_KEEP_AST").is_none() && std::env::var_os("RH_EAGER_COMPILE").is_none()
}

#[test]
fn reparsed_functions_behave_like_parsed_ones() {
    let mut r = Realm::new();
    let before = reparse_count();
    r.eval(SRC, "t.js").unwrap();
    assert_eq!(run(&mut r, "all()"), EXPECT);
    // A second round runs the compiled code again.
    assert_eq!(run(&mut r, "all()"), EXPECT);
    if expect_reparse() {
        assert!(reparse_count() > before + 10, "functions are parsed again on first call");
    }
}

#[test]
fn reparsed_functions_in_a_long_script() {
    // Past the size where the parser skips long bodies: nested bodies are
    // skipped inside the functions that are parsed again.
    let mut src = String::from(SRC);
    src.push_str("\nvar pad = [");
    while src.len() < 40_000 {
        src.push_str("function padding(a, b) { var s = 0; for (var i = 0; i < a; i++) { s += i * b; } return s; },\n");
    }
    src.push_str("0];\n");
    let mut r = Realm::new();
    r.eval(&src, "t.js").unwrap();
    assert_eq!(run(&mut r, "all()"), EXPECT);
    assert_eq!(run(&mut r, "pad[0](4, 2)"), "12");
}

#[test]
fn to_string_keeps_the_exact_text() {
    let mut r = Realm::new();
    r.eval(SRC, "t.js").unwrap();
    assert_eq!(run(&mut r, "decl.toString()"), "function decl(a, b = 2) { return a + b; }");
    assert_eq!(run(&mut r, "asyn.toString()"), "async /* c */ function (x) { return x; }");
    assert_eq!(run(&mut r, "arrow.toString()"), "(a, b) => a + b");
    assert_eq!(run(&mut r, "obj.m.toString()"), "m(x) { return x + 1; }");
    assert_eq!(run(&mut r, "Object.getOwnPropertyDescriptor(obj, 'g').get.toString()"), "get g() { return 7; }");
    assert_eq!(run(&mut r, "A.sm.toString()"), "sm() { return this.name; }");
    // ... before and after the first call.
    assert_eq!(run(&mut r, "decl(1) + arrow(1, 1)"), "5");
    assert_eq!(run(&mut r, "decl.toString() + arrow.toString()"), "function decl(a, b = 2) { return a + b; }(a, b) => a + b");
}

#[test]
fn syntax_errors_are_still_early() {
    // A syntax error in a never called function rejects the whole script.
    let mut src = String::from("function ok() { return 1; }\nfunction bad() { let a; let a; }\n");
    for _ in 0..2 {
        let mut r = Realm::new();
        assert!(r.eval(&src, "t.js").is_err());
        while src.len() < 40_000 {
            src.push_str("function padding(a, b) { var s = 0; for (var i = 0; i < a; i++) { s += i * b; } return s; }\n");
        }
    }
}

#[test]
fn function_constructor_binds_no_name() {
    let mut r = Realm::new();
    assert_eq!(run(&mut r, "new Function('return typeof anonymous')()"), "undefined");
    assert_eq!(run(&mut r, "new Function('return function() { return typeof anonymous; }')()()"), "undefined");
}
