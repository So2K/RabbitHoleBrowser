//! Engine side of same-document view transitions. The script crate drives the
//! state machine (`js/view_transitions.js`) and calls these hooks through
//! `HostEnv::view_transition`. The bodies here only validate names; the
//! rendering (capture, pseudo-element tree, animations) replaces them.

use std::collections::HashSet;

use rabbithole_dom::Document;

use crate::{Engine, Page};

/// The `view-transition-name` of every rendered element, in tree order, with
/// the root element named `root`. `Err` on a duplicate name.
fn collect_names(page: &Page) -> Result<Vec<(rabbithole_dom::NodeId, String)>, String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for node in page.doc.descendants(Document::ROOT) {
        if page.doc.tag(node).is_none() {
            continue;
        }
        let Some(style) = page.styles.get(node) else { continue };
        let Some(name) = rabbithole_style::props::keyword_props::computed(style, "view-transition-name") else { continue };
        if name == "none" || page.layout.box_in_document(&page.doc, node).is_none() {
            continue;
        }
        let name = match name.as_str() {
            "auto" | "match-element" => format!("-rh-element-{}", node),
            _ => name,
        };
        if !seen.insert(name.clone()) {
            return Err(format!("InvalidStateError: Transition was aborted because of invalid state: duplicate view-transition-name '{name}'"));
        }
        out.push((node, name));
    }
    Ok(out)
}

impl Engine {
    /// Capture the old state: flush style and layout, collect the named elements.
    pub(crate) fn vt_capture_old(&self, page: &mut Page) -> Result<(), String> {
        self.flush_layout(page);
        collect_names(page).map(|_| ())
    }

    /// Capture the new state and start the pseudo-element animations.
    pub(crate) fn vt_capture_new(&self, page: &mut Page) -> Result<(), String> {
        self.flush_layout(page);
        collect_names(page).map(|_| ())
    }

    /// Whether the pseudo-element animations still run.
    pub(crate) fn vt_running(&self, _page: &Page) -> bool {
        false
    }

    /// Tear down: drop the pseudo-element tree and stop render suppression.
    pub(crate) fn vt_end(&self, _page: &mut Page) {}
}
