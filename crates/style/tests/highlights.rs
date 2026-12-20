use rabbithole_css::parse_stylesheet;
use rabbithole_style::{Color, MatchState, MediaEnv, StyleEngine, StyleOptions};
use std::rc::Rc;

#[test]
fn highlight_inheritance_shares_only_equivalent_styles() {
    let doc = rabbithole_html::parse("<main id=m><span id=a>one</span><span id=b>two</span><span id=c><b id=d>three</b></span><i id=e>four</i><i id=f>five</i></main>");
    let sheets = [parse_stylesheet(r#"
        main::selection { color: red; text-shadow: 1px 2px 3px blue }
        #b::selection { color: red }
        #c::selection { color: lime }
        i::selection { text-shadow: none }
    "#)];
    let env = MediaEnv { width: 800., height: 600., screen: true, scripting: true };
    let mut engine = StyleEngine::new(&sheets, &env);
    let opts = StyleOptions { state: &MatchState::default(), resolve_url: &|_, _| None, document_base: "" };
    let tree = engine.full(&doc, &sheets, &opts);
    let [m, a, b, c, d, e, f] = ["m", "a", "b", "c", "d", "e", "f"].map(|id| doc.element_by_id(id).unwrap());
    // Resolve a deep descendant before requesting its ancestor explicitly.
    let styles = engine.selection_styles(&doc, &opts, &tree, &[a, b, d, c, e, f, a]);
    let at = |n| &styles.by_element[&n];
    assert_eq!(at(a).color, Some(Color::rgb(255, 0, 0)));
    assert_eq!(at(a).shadows.as_ref().unwrap().len(), 1);
    assert_eq!(at(d).color, Some(Color::rgb(0, 255, 0)));
    assert_eq!(at(d).shadows, at(a).shadows);
    assert_eq!(at(e).color, at(a).color);
    assert!(at(e).shadows.as_ref().unwrap().is_empty());
    assert!(Rc::ptr_eq(at(m), at(a)));
    assert!(Rc::ptr_eq(at(a), at(b)));
    assert!(Rc::ptr_eq(at(c), at(d)));
    assert!(Rc::ptr_eq(at(e), at(f)));
    assert!(!Rc::ptr_eq(at(b), at(c)));
    assert!(!Rc::ptr_eq(at(b), at(e)));
}

#[test]
fn custom_highlights_resolve_local_values_before_sharing() {
    use rabbithole_css::{selector::highlight_atom, PseudoElement};
    let doc = rabbithole_html::parse("<main><span id=a>one</span><span id=b>two</span><span id=c>three</span></main>");
    let sheets = [parse_stylesheet(r#"
        main { --ink: red }
        #b, #c { --ink: blue }
        main::highlight(find) { background-color: yellow }
        span::highlight(find) { color: var(--ink) }
        span::selection { color: lime }
    "#)];
    let env = MediaEnv { width: 800., height: 600., screen: true, scripting: true };
    let mut engine = StyleEngine::new(&sheets, &env);
    let opts = StyleOptions { state: &MatchState::default(), resolve_url: &|_, _| None, document_base: "" };
    let tree = engine.full(&doc, &sheets, &opts);
    let nodes = ["a", "b", "c"].map(|id| doc.element_by_id(id).unwrap());
    let [a, b, c] = nodes;
    let found = engine.highlight_styles(&doc, &opts, &tree, &nodes, PseudoElement::Highlight(highlight_atom("find")));
    let selected = engine.selection_styles(&doc, &opts, &tree, &nodes);
    assert_eq!(found.by_element[&a].color, Some(Color::rgb(255, 0, 0)));
    assert_eq!(found.by_element[&b].color, Some(Color::rgb(0, 0, 255)));
    assert_eq!(found.by_element[&c].background, Some(Color::rgb(255, 255, 0)));
    assert!(!Rc::ptr_eq(&found.by_element[&a], &found.by_element[&b]));
    assert!(Rc::ptr_eq(&found.by_element[&b], &found.by_element[&c]));
    assert_eq!(selected.by_element[&b].color, Some(Color::rgb(0, 255, 0)));
    assert_eq!(selected.by_element[&b].background, None);
}
