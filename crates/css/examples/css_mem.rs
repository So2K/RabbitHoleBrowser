//! Retained heap of parsed style sheets: `cargo run --release -p rabbithole-css --example css_mem -- <file.html>`
//!
//! Parses every inline `<style>` block of the file with `parse_stylesheet` and reports the live heap bytes
//! the parsed sheets keep (counting allocator: requested sizes, so Vec capacity slack is included), then a
//! breakdown by structure estimated from sizes and capacities.
use rabbithole_css::selector::{Combinator, Compound, Pseudo};
use rabbithole_css::{Declaration, Rule, Selector, Token};
use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashSet;
use std::mem::size_of;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::Arc;

static LIVE: AtomicIsize = AtomicIsize::new(0);
struct Counting;
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        LIVE.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        LIVE.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}
#[global_allocator]
static A: Counting = Counting;

#[derive(Default)]
struct B {
    rule_vec: usize,
    rule_vec_slack: usize,
    selectors_arc: usize,
    selectors_vec: usize,
    selectors_vec_slack: usize,
    compounds: usize,
    compounds_slack: usize,
    combinators: usize,
    strings: usize,
    class_vecs: usize,
    attrs: usize,
    pseudos: usize,
    decl_structs: usize,
    decl_names: usize,
    token_vecs: usize,
    token_slack: usize,
    token_strings: usize,
    n_rules: usize,
    n_selectors: usize,
    n_compounds: usize,
    n_decls: usize,
    n_tokens: usize,
    n_classes: usize,
    uniq_classes: HashSet<String>,
    uniq_decl_blocks: HashSet<usize>,
}

fn tok(t: &Token, b: &mut B) {
    use Token::*;
    if let Ident(s) | Function(s) | AtKeyword(s) | Hash(s) | HashUnrestricted(s) | String(s) | Url(s) | Dimension(_, s) = t {
        b.token_strings += s.capacity();
    }
}
fn decls(d: &[Declaration], b: &mut B) {
    b.decl_structs += d.len() * size_of::<Declaration>();
    for x in d {
        b.n_decls += 1;
        b.decl_names += x.name.capacity();
        b.token_vecs += x.value.len() * size_of::<Token>();
        b.token_slack += (x.value.capacity() - x.value.len()) * size_of::<Token>();
        b.n_tokens += x.value.len();
        for t in &x.value {
            tok(t, b);
        }
    }
}
fn comp(c: &Compound, seen: &mut HashSet<usize>, b: &mut B) {
    b.n_compounds += 1;
    // Shared names (`Arc<str>`) are counted once, with their reference counts.
    let mut shared = |s: &Arc<str>, b: &mut B| {
        if seen.insert(Arc::as_ptr(s) as *const u8 as usize) {
            b.strings += 16 + s.len();
        }
    };
    if let Some(t) = &c.tag {
        shared(t, b);
    }
    b.strings += c.id.as_ref().map_or(0, |s| s.len());
    b.class_vecs += c.classes.len() * size_of::<Arc<str>>();
    for s in c.classes.iter() {
        shared(s, b);
        b.n_classes += 1;
        b.uniq_classes.insert(s.to_string());
    }
    b.attrs += c.attrs.len() * size_of::<rabbithole_css::selector::AttrSelector>();
    for a in &c.attrs {
        b.strings += a.name.capacity() + a.value.capacity();
    }
    b.pseudos += c.pseudos.len() * size_of::<Pseudo>();
    for p in &c.pseudos {
        match p {
            Pseudo::NthChildOf(_, _, l) | Pseudo::NthLastChildOf(_, _, l) | Pseudo::Not(l) | Pseudo::Is(l) | Pseudo::Where(l) | Pseudo::Host(l) | Pseudo::HostContext(l) | Pseudo::Slotted(l) => list(l, l.capacity(), seen, b),
            Pseudo::Nesting(a) => {
                if seen.insert(Arc::as_ptr(a) as usize) {
                    b.selectors_arc += 16 + size_of::<Vec<Selector>>();
                    list(a, a.capacity(), seen, b)
                }
            }
            Pseudo::Has(v) => {
                b.pseudos += v.capacity() * size_of::<(Combinator, Selector)>();
                for (_, s) in v {
                    one(s, seen, b)
                }
            }
            Pseudo::Lang(v) | Pseudo::Part(v) => b.pseudos += v.capacity() * size_of::<String>() + v.iter().map(String::capacity).sum::<usize>(),
            _ => {}
        }
    }
}
fn one(s: &Selector, seen: &mut HashSet<usize>, b: &mut B) {
    b.n_selectors += 1;
    b.compounds += s.compounds.len() * size_of::<Compound>();
    b.compounds_slack += (s.compounds.capacity() - s.compounds.len()) * size_of::<Compound>();
    b.combinators += s.combinators.capacity() * size_of::<Combinator>();
    for c in &s.compounds {
        comp(c, seen, b);
    }
}
fn list(l: &[Selector], cap: usize, seen: &mut HashSet<usize>, b: &mut B) {
    b.selectors_vec += l.len() * size_of::<Selector>();
    b.selectors_vec_slack += (cap - l.len()) * size_of::<Selector>();
    for s in l {
        one(s, seen, b);
    }
}
fn rules(r: &[Rule], cap: usize, seen: &mut HashSet<usize>, b: &mut B) {
    b.rule_vec += r.len() * size_of::<Rule>();
    b.rule_vec_slack += (cap - r.len()) * size_of::<Rule>();
    for r in r {
        match r {
            Rule::Style(st) => {
                b.n_rules += 1;
                if seen.insert(Arc::as_ptr(&st.selectors) as usize) {
                    b.selectors_arc += 16 + size_of::<Vec<Selector>>();
                    list(&st.selectors, st.selectors.capacity(), seen, b);
                }
                if b.uniq_decl_blocks.insert(Arc::as_ptr(&st.declarations) as *const Declaration as usize) {
                    b.selectors_arc += 16;
                    decls(&st.declarations, b);
                }
            }
            Rule::Media { rules: v, .. } | Rule::Supports { rules: v, .. } => self::rules(v, v.capacity(), seen, b),
            Rule::FontFace(d) | Rule::ColorProfile { declarations: d, .. } | Rule::PositionTry { declarations: d, .. } | Rule::CounterStyle { declarations: d, .. } | Rule::Property { declarations: d, .. } => decls(d, b),
            Rule::Keyframes { frames, .. } => {
                for f in frames {
                    decls(&f.declarations, b);
                }
            }
            _ => {}
        }
    }
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: css_mem <file.html>");
    let html = std::fs::read_to_string(path).unwrap();
    let mut blocks = Vec::new();
    let mut rest = html.as_str();
    while let Some(i) = rest.find("<style") {
        let after = &rest[i..];
        let Some(open) = after.find('>') else { break };
        let Some(close) = after.find("</style") else { break };
        blocks.push(after[open + 1..close].to_string());
        rest = &after[close + 7..];
    }
    let src_bytes: usize = blocks.iter().map(String::len).sum();
    let before = LIVE.load(Ordering::Relaxed);
    let sheets: Vec<_> = blocks.iter().map(|s| rabbithole_css::parse_stylesheet(s)).collect();
    let live = LIVE.load(Ordering::Relaxed) - before;
    let mut b = B::default();
    let mut seen = HashSet::new();
    for s in &sheets {
        rules(&s.rules, s.rules.capacity(), &mut seen, &mut b);
    }
    let est = b.rule_vec + b.rule_vec_slack + b.selectors_arc + b.selectors_vec + b.selectors_vec_slack + b.compounds + b.compounds_slack + b.combinators + b.strings + b.class_vecs + b.attrs + b.pseudos + b.decl_structs + b.decl_names + b.token_vecs + b.token_slack + b.token_strings;
    println!("blocks={} source_bytes={src_bytes}", blocks.len());
    println!("REAL_LIVE_BYTES={live} ({:.2}x source)  estimate_by_walk={est}  unexplained={}", live as f64 / src_bytes as f64, live - est as isize);
    println!("rules={} selectors={} compounds={} declarations={} tokens={} classes={} unique_classes={}", b.n_rules, b.n_selectors, b.n_compounds, b.n_decls, b.n_tokens, b.n_classes, b.uniq_classes.len());
    for (k, v) in [
        ("rule_vec", b.rule_vec), ("rule_vec_slack", b.rule_vec_slack), ("selector_arc+vec_hdr+declarc", b.selectors_arc), ("selector_vec", b.selectors_vec), ("selector_vec_slack", b.selectors_vec_slack),
        ("compounds", b.compounds), ("compounds_slack", b.compounds_slack), ("combinators", b.combinators), ("strings(tag,id,class,attr)", b.strings), ("class_vecs", b.class_vecs),
        ("attr_selectors", b.attrs), ("pseudos", b.pseudos), ("decl_structs", b.decl_structs), ("decl_names", b.decl_names), ("token_vecs", b.token_vecs), ("token_slack", b.token_slack), ("token_strings", b.token_strings),
    ] {
        println!("  {k:32} {v:>10} {:5.1}%", v as f64 * 100.0 / est as f64);
    }
    println!("sizes: Rule={} StyleRule={} Selector={} Compound={} Pseudo={} AttrSelector={} Declaration={} Token={} String={}", size_of::<Rule>(), size_of::<rabbithole_css::StyleRule>(), size_of::<Selector>(), size_of::<Compound>(), size_of::<Pseudo>(), size_of::<rabbithole_css::selector::AttrSelector>(), size_of::<Declaration>(), size_of::<Token>(), size_of::<String>());
    std::hint::black_box(&sheets);
}
