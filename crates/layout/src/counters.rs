//! CSS counters (CSS 2.1 §12.4) and quote nesting state, tracked in tree
//! order while the box tree is built.

/// One counter instance (CSS Lists 3 §4.4): shared by every counters set
/// that contains it, so a change made anywhere in tree order is seen by
/// everything after it.
#[derive(Debug, Clone)]
struct Inst {
    name: String,
    value: i32,
    reversed: bool,
    /// Frame index of the parent of the creating element: the creator is
    /// the current element or one of its previous siblings when this
    /// equals the parent's frame index.
    parent: usize,
}

#[derive(Debug, Clone)]
struct Frame {
    /// The counters set of the element.
    set: Vec<usize>,
    /// The counters set of the last finished child (its previous sibling's
    /// set, for the next child).
    sibling: Option<Vec<usize>>,
    /// For a style-contained element: the inherited set before cloning,
    /// which is what its next sibling inherits.
    outer: Option<Vec<usize>>,
    /// Arena length before the element, and after its own operations.
    pre_len: usize,
    mark: usize,
}

/// The CSS counters in effect, tracked in tree order while the box tree is
/// built: each element has a counters set made of its parent's set plus
/// those of its previous sibling that the parent's lacks by name.
#[derive(Debug, Clone)]
pub(crate) struct Counters {
    insts: Vec<Inst>,
    frames: Vec<Frame>,
}

impl PartialEq for Counters {
    fn eq(&self, other: &Self) -> bool {
        let resolve = |c: &Counters, ids: &[usize]| -> Vec<(String, i32, bool, usize)> {
            ids.iter().map(|&i| (c.insts[i].name.clone(), c.insts[i].value, c.insts[i].reversed, c.insts[i].parent)).collect()
        };
        self.frames.len() == other.frames.len()
            && self.frames.iter().zip(&other.frames).all(|(a, b)| {
                resolve(self, &a.set) == resolve(other, &b.set)
                    && a.sibling.as_deref().map(|s| resolve(self, s)) == b.sibling.as_deref().map(|s| resolve(other, s))
            })
    }
}

impl Counters {
    pub fn new() -> Self {
        Counters { insts: Vec::new(), frames: vec![Frame { set: Vec::new(), sibling: None, outer: None, pre_len: 0, mark: 0 }] }
    }

    /// Enter an element: its set is inherited from its parent and previous
    /// sibling.
    pub fn enter(&mut self) {
        let parent = self.frames.last().expect("root frame");
        let mut set = parent.set.clone();
        if let Some(sib) = &parent.sibling {
            for &id in sib {
                if !set.iter().any(|&s| self.insts[s].name == self.insts[id].name) {
                    set.push(id);
                }
            }
        }
        let len = self.insts.len();
        self.frames.push(Frame { set, sibling: None, outer: None, pre_len: len, mark: len });
    }

    /// Enter a style-contained element (CSS Contain 2 §3.3): the counters
    /// it changes are copies, so nothing reaches the counters outside.
    pub fn enter_contained(&mut self) {
        self.enter();
        let frame = self.frames.last_mut().expect("frame");
        let outer = frame.set.clone();
        let mut set = Vec::with_capacity(outer.len());
        for &id in &outer {
            let copy = self.insts[id].clone();
            self.insts.push(copy);
            set.push(self.insts.len() - 1);
        }
        let frame = self.frames.last_mut().expect("frame");
        frame.set = set;
        frame.outer = Some(outer);
        frame.mark = self.insts.len();
    }

    /// The element's own counter operations are done: what follows belongs
    /// to its descendants.
    pub fn seal(&mut self) {
        let len = self.insts.len();
        if let Some(f) = self.frames.last_mut() {
            f.mark = len;
        }
    }

    pub fn leave(&mut self) {
        if self.frames.len() > 1 {
            let f = self.frames.pop().expect("frame");
            self.insts.truncate(if f.outer.is_some() { f.pre_len } else { f.mark });
            let passed = f.outer.unwrap_or(f.set);
            if let Some(p) = self.frames.last_mut() {
                p.sibling = Some(passed);
            }
        }
    }

    fn top(&self) -> &Frame {
        self.frames.last().expect("frame")
    }

    fn innermost(&self, name: &str) -> Option<usize> {
        self.top().set.iter().rposition(|&i| self.insts[i].name == name)
    }

    /// Instantiate a counter on the current element (CSS Lists 3 §4.4.2).
    pub fn reset(&mut self, name: &str, value: i32, reversed: bool) {
        let parent = self.frames.len().saturating_sub(2);
        if let Some(pos) = self.innermost(name) {
            let id = self.top().set[pos];
            if self.insts[id].parent == parent {
                self.frames.last_mut().expect("frame").set.remove(pos);
            }
        }
        self.insts.push(Inst { name: name.to_string(), value, reversed, parent });
        let id = self.insts.len() - 1;
        self.frames.last_mut().expect("frame").set.push(id);
    }

    fn ensure(&mut self, name: &str) -> usize {
        if self.innermost(name).is_none() {
            self.reset(name, 0, false);
        }
        let pos = self.innermost(name).expect("instantiated");
        self.top().set[pos]
    }

    /// `counter-increment: name by`.
    pub fn increment(&mut self, name: &str, by: i32) {
        let id = self.ensure(name);
        // An increment that would overflow is not applied.
        if let Some(v) = self.insts[id].value.checked_add(by) {
            self.insts[id].value = v;
        }
    }

    /// `counter-set: name value`.
    pub fn set(&mut self, name: &str, value: i32) {
        let id = self.ensure(name);
        self.insts[id].value = value;
    }

    /// Is the innermost counter `name` reversed?
    pub fn is_reversed(&self, name: &str) -> bool {
        self.innermost(name).is_some_and(|p| self.insts[self.top().set[p]].reversed)
    }

    /// Innermost value of `name` (0 when none).
    pub fn value(&self, name: &str) -> i32 {
        self.innermost(name).map_or(0, |p| self.insts[self.top().set[p]].value)
    }

    /// All instances of `name` in scope, outermost first (for `counters()`).
    pub fn values(&self, name: &str) -> Vec<i32> {
        let v: Vec<i32> = self.top().set.iter().filter(|&&i| self.insts[i].name == name).map(|&i| self.insts[i].value).collect();
        if v.is_empty() {
            vec![0]
        } else {
            v
        }
    }
}

/// Quote nesting depth for `open-quote` / `close-quote`.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct Quotes {
    pub depth: usize,
}

const DEFAULT_QUOTES: [(&str, &str); 2] = [("\u{201c}", "\u{201d}"), ("\u{2018}", "\u{2019}")];

impl Quotes {
    fn pair(pairs: &[(String, String)], depth: usize) -> (String, String) {
        if pairs.is_empty() {
            let (o, c) = DEFAULT_QUOTES[depth.min(DEFAULT_QUOTES.len() - 1)];
            (o.to_string(), c.to_string())
        } else {
            pairs[depth.min(pairs.len() - 1)].clone()
        }
    }

    pub fn open(&mut self, pairs: &[(String, String)]) -> String {
        let (o, _) = Self::pair(pairs, self.depth);
        self.depth += 1;
        o
    }

    pub fn close(&mut self, pairs: &[(String, String)]) -> String {
        self.depth = self.depth.saturating_sub(1);
        let (_, c) = Self::pair(pairs, self.depth);
        c
    }

    pub fn no_open(&mut self) {
        self.depth += 1;
    }

    pub fn no_close(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_scopes() {
        let mut c = Counters::new();
        c.enter(); // body
        c.reset("s", 0, false);
        c.seal();
        c.enter();
        c.increment("s", 1);
        c.seal();
        assert_eq!(c.value("s"), 1);
        c.leave();
        c.enter(); // nested element with its own reset
        c.reset("s", 10, false);
        c.increment("s", 1);
        c.seal();
        assert_eq!(c.value("s"), 11);
        assert_eq!(c.values("s"), vec![1, 11]);
        c.leave();
        c.enter();
        c.increment("s", 1);
        c.seal();
        assert_eq!(c.value("s"), 2);
        c.leave();
    }

    #[test]
    fn nested_reset_is_not_passed_to_siblings() {
        let mut c = Counters::new();
        c.enter();
        c.reset("c", 0, false);
        c.seal();
        c.enter();
        c.increment("c", 1);
        c.seal();
        c.leave();
        c.enter();
        c.reset("c", 98, false);
        c.increment("c", 1);
        c.seal();
        assert_eq!(c.value("c"), 99);
        c.leave();
        c.enter();
        c.increment("c", 1);
        c.seal();
        assert_eq!(c.value("c"), 2);
        c.leave();
    }

    #[test]
    fn quotes_nest() {
        let mut q = Quotes::default();
        assert_eq!(q.open(&[]), "\u{201c}");
        assert_eq!(q.open(&[]), "\u{2018}");
        assert_eq!(q.close(&[]), "\u{2019}");
        assert_eq!(q.close(&[]), "\u{201d}");
    }
}
