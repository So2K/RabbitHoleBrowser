//! Character data can reuse the immutable text of a large inline script.
//! Ordinary text stays in a String for streaming parser appends.

use std::{fmt, ops::Deref, sync::Arc};

#[derive(Clone)]
pub enum CharacterData {
    Owned(String),
    Shared(Arc<str>),
}

impl From<String> for CharacterData {
    fn from(s: String) -> Self {
        Self::Owned(s)
    }
}

impl From<&str> for CharacterData {
    fn from(s: &str) -> Self {
        Self::Owned(s.into())
    }
}

impl CharacterData {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Owned(s) => s,
            Self::Shared(s) => s,
        }
    }

    pub fn push_str(&mut self, tail: &str) {
        match self {
            Self::Owned(s) => s.push_str(tail),
            Self::Shared(s) => {
                let mut out = String::with_capacity(s.len() + tail.len());
                out.push_str(s);
                out.push_str(tail);
                *self = Self::Owned(out);
            }
        }
    }

    pub(crate) fn into_string(self) -> String {
        match self {
            Self::Owned(s) => s,
            Self::Shared(s) => s.to_string(),
        }
    }
}

impl Deref for CharacterData {
    type Target = str;
    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl PartialEq<str> for CharacterData {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl fmt::Display for CharacterData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self.as_str(), f)
    }
}

impl fmt::Debug for CharacterData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.as_str(), f)
    }
}

impl crate::Document {
    /// Only storage changes. Preserve all text nodes, live ranges and
    /// mutation records, even if a script modified a later script element.
    pub fn share_script_text(&mut self, script: crate::NodeId, source: Arc<str>) -> bool {
        if script >= self.nodes.len() || !self.is_element(script, "script") {
            return false;
        }
        let Some(child) = self.first_child(script) else { return false };
        if self.last_child(script) != Some(child) {
            return false;
        }
        let crate::NodeData::Text(data) = &mut self.nodes[child].data else { return false };
        if data.as_str() != &*source {
            return false;
        }
        *data = CharacterData::Shared(source);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Document, NodeData};

    #[test]
    fn sharing_does_not_change_live_text_or_mutation_records() {
        let mut doc = Document::new();
        let script = doc.create_element("script", vec![]);
        let child = doc.create_text("first");
        doc.append_child(Document::ROOT, script);
        doc.append_child(script, child);
        doc.track_mutations(true);
        let text: Arc<str> = Arc::from("first");
        assert!(!doc.share_script_text(script, Arc::from("different")));
        assert!(doc.share_script_text(script, text.clone()));
        assert!(doc.take_mutations().is_empty());
        assert_eq!(doc.text(child).unwrap().as_ptr(), text.as_ptr());
        let mut copy = doc.clone();
        let NodeData::Text(value) = &mut copy.node_mut(child).data else { unreachable!() };
        value.push_str(" in copy");
        assert_eq!(copy.text(child), Some("first in copy"));
        assert_eq!(doc.text(child), Some("first"));
        doc.set_text(child, "changed");
        assert_eq!(doc.text(child), Some("changed"));
        assert_eq!(&*text, "first");
        assert!(!doc.take_mutations().is_empty());
    }

    #[test]
    fn sharing_never_merges_multiple_text_nodes() {
        let mut doc = Document::new();
        let script = doc.create_element("script", vec![]);
        let first = doc.create_text("a");
        let last = doc.create_text("b");
        doc.append_child(script, first);
        doc.append_child(script, last);
        assert!(!doc.share_script_text(script, Arc::from("ab")));
        assert!(!doc.share_script_text(script, Arc::from("a")));
        assert_eq!(doc.text(first), Some("a"));
        assert_eq!(doc.text(last), Some("b"));
    }
}
