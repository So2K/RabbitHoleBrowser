//! postMessage routing between renderers of one tab's frame tree. Pure
//! functions over the browser's own record of each remote frame: nothing
//! here trusts a renderer for an endpoint's identity or origin. A renderer
//! only names a position (an ancestor index, or a level and a token) that
//! this module resolves against the tree and then validates.
//!
//! Each remote frame lists its ancestors, nearest first. The first ones are
//! frames of its owner's renderer (the owner itself, then its local
//! ancestors up to the owner's root), the rest repeat the owner's own list.

use super::{Route, CHILD};
use crate::gui::ipc::sites;
use rabbithole_engine::net::Url;

/// What routing needs to know about one remote frame.
pub(super) struct Link<'a> {
    pub owner: Route,
    /// The frame's committed document renderer, when it has one.
    pub route: Option<Route>,
    pub id: u64,
    pub navigation: u64,
    pub ancestors: &'a [String],
    /// Origin of the committed document.
    pub origin: Option<String>,
}

/// One validated hop through the browser.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Plan {
    /// The renderer that receives the message.
    pub dest: Route,
    /// Message addressing as delivered (see `RemoteMessage`).
    pub id: u64,
    pub navigation: u64,
    pub hop: u32,
    pub desc: u64,
    /// Sender and receiver origins for the targetOrigin check.
    pub from: String,
    pub to: String,
}

fn owner_link<'a, 'b>(links: &'b [Link<'a>], pos: usize) -> Option<usize> {
    let owner = links[pos].owner;
    if owner.tab & CHILD == 0 { return None; }
    links.iter().position(|l| l.route == Some(owner))
}

/// Ancestors of `pos` that live in its owner's renderer.
fn local_count(links: &[Link], pos: usize) -> Option<usize> {
    let inherited = owner_link(links, pos).map_or(0, |o| links[o].ancestors.len());
    links[pos].ancestors.len().checked_sub(inherited)
}

/// Is `pos` the frame `head` or one of its descendants?
fn within(links: &[Link], mut pos: usize, head: usize) -> bool {
    for _ in 0..=links.len() {
        if pos == head { return true; }
        let Some(next) = owner_link(links, pos) else { return false };
        pos = next;
    }
    false
}

/// The origin of a same-site local frame of the sender's renderer. The
/// renderer may name it, but never one outside the site it was started for.
fn claimed_origin(document: &str, claimed: &str) -> Option<String> {
    if claimed.is_empty() { return Some(document.to_string()); }
    let (document, claimed) = (Url::parse_absolute(document)?, Url::parse_absolute(claimed)?);
    (claimed.is_http() && claimed.origin() != "null" && sites::key_for_url(&claimed) == sites::key_for_url(&document))
        .then(|| claimed.origin())
}

/// `sender` (a frame's own renderer) posts to its ancestor `hop`. `claimed`
/// is the origin of the local frame that sends it, or empty for the
/// document itself.
pub(super) fn upwards(links: &[Link], sender: Route, hop: u32, claimed: &str) -> Option<Plan> {
    let pos = links.iter().position(|l| l.route == Some(sender))?;
    let level = hop as usize;
    let to = links[pos].ancestors.get(level)?.clone();
    let from = claimed_origin(links[pos].origin.as_deref()?, claimed)?;
    let (mut head, mut rest) = (pos, level);
    loop {
        let local = local_count(links, head)?;
        if rest < local { break; }
        rest -= local;
        head = owner_link(links, head)?;
    }
    let desc = if head == pos { 0 } else if sender.epoch != 0 { sender.epoch } else { return None };
    Some(Plan {
        dest: links[head].owner, id: links[head].id, navigation: links[head].navigation,
        hop: rest as u32, desc, from, to,
    })
}

/// A frame of `owner`'s renderer, `hop` levels above the frame that owns
/// the remote child (`id`, `navigation`), posts to that child or, when
/// `desc` is not 0, to the descendant with that token.
pub(super) fn downwards(links: &[Link], owner: Route, id: u64, navigation: u64, desc: u64, hop: u32) -> Option<Plan> {
    let head = links.iter().position(|l| l.owner == owner && l.id == id && l.navigation == navigation)?;
    if hop as usize >= local_count(links, head)? { return None; }
    let from = links[head].ancestors.get(hop as usize)?.clone();
    let target = if desc == 0 { head } else {
        let t = links.iter().position(|l| l.route.is_some_and(|r| r.epoch == desc))?;
        if !within(links, t, head) { return None; }
        t
    };
    let to = links[target].origin.clone()?;
    let index = links[target].ancestors.len().checked_sub(links[head].ancestors.len())? + hop as usize;
    links[target].ancestors.get(index)?;
    Some(Plan { dest: links[target].route?, id: 0, navigation: 0, hop: index as u32, desc: 0, from, to })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "http://a.test";
    const B: &str = "http://b.test";
    const C: &str = "http://c.test";

    fn top() -> Route { Route { tab: 1, epoch: 1 } }
    fn child(n: u64) -> Route { Route { tab: CHILD | n, epoch: n } }
    fn link<'a>(owner: Route, n: u64, ancestors: &'a [String], origin: &str) -> Link<'a> {
        Link { owner, route: Some(child(n)), id: n * 10, navigation: n * 100, ancestors, origin: Some(origin.into()) }
    }
    fn s(list: &[&str]) -> Vec<String> { list.iter().map(|x| x.to_string()).collect() }

    // Top document A (renderer top) > B (renderer 2) > C (renderer 3).
    #[test]
    fn a_grandchild_reaches_the_top_and_the_top_replies_to_it() {
        let (ab, bc) = (s(&[A]), s(&[B, A]));
        let links = [link(top(), 2, &ab, B), link(child(2), 3, &bc, C)];
        let up = upwards(&links, child(3), 1, "").unwrap();
        assert_eq!((up.dest, up.id, up.navigation, up.hop, up.desc), (top(), 20, 200, 0, 3));
        assert_eq!((up.from.as_str(), up.to.as_str()), (C, A));
        let parent = upwards(&links, child(3), 0, "").unwrap();
        assert_eq!((parent.dest, parent.id, parent.hop, parent.desc), (child(2), 30, 0, 0));
        assert!(upwards(&links, child(3), 2, "").is_none());
        let down = downwards(&links, top(), 20, 200, 3, 0).unwrap();
        assert_eq!((down.dest, down.id, down.hop, down.desc), (child(3), 0, 1, 0));
        assert_eq!((down.from.as_str(), down.to.as_str()), (A, C));
        // Direct child, as before.
        let direct = downwards(&links, top(), 20, 200, 0, 0).unwrap();
        assert_eq!((direct.dest, direct.hop), (child(2), 0));
        // Not a descendant of the addressed child, or a bad token.
        assert!(downwards(&links, top(), 20, 200, 99, 0).is_none());
        assert!(downwards(&links, top(), 20, 201, 0, 0).is_none());
        assert!(downwards(&links, child(2), 20, 200, 0, 0).is_none());
    }

    // A (top) > A (local) > B (renderer 2) > A (renderer 3, remote of B).
    #[test]
    fn local_ancestors_share_their_renderer_and_a_hop_picks_the_frame() {
        let (ab, ba) = (s(&[A, A]), s(&[B, A, A]));
        let links = [link(top(), 2, &ab, B), link(child(2), 3, &ba, A)];
        // From B: parent is the local A (hop 0 in the top renderer), top is hop 1.
        let p0 = upwards(&links, child(2), 0, "").unwrap();
        let p1 = upwards(&links, child(2), 1, "").unwrap();
        assert_eq!((p0.dest, p0.id, p0.hop, p0.desc), (top(), 20, 0, 0));
        assert_eq!((p1.dest, p1.id, p1.hop, p1.desc), (top(), 20, 1, 0));
        assert!(upwards(&links, child(2), 2, "").is_none());
        // From the innermost A: levels 1..3 land in B's, then the top renderer.
        let via_b = upwards(&links, child(3), 0, "").unwrap();
        assert_eq!((via_b.dest, via_b.id, via_b.hop, via_b.desc), (child(2), 30, 0, 0));
        let local = upwards(&links, child(3), 1, "").unwrap();
        assert_eq!((local.dest, local.id, local.hop, local.desc), (top(), 20, 0, 3));
        let root = upwards(&links, child(3), 2, "").unwrap();
        assert_eq!((root.dest, root.hop, root.desc, root.to.as_str()), (top(), 1, 3, A));
        // The top frame replies to the innermost A: it is the sender at hop 1.
        let down = downwards(&links, top(), 20, 200, 3, 1).unwrap();
        assert_eq!((down.dest, down.hop, down.from.as_str(), down.to.as_str()), (child(3), 2, A, A));
        // A level above the owner's root does not exist.
        assert!(downwards(&links, top(), 20, 200, 3, 2).is_none());
    }

    #[test]
    fn a_local_frame_may_claim_only_an_origin_of_its_own_site() {
        let ab = s(&[A]);
        let links = [link(top(), 2, &ab, "http://www.b.test")];
        let up = upwards(&links, child(2), 0, "http://sub.b.test:81").unwrap();
        assert_eq!(up.from, "http://sub.b.test:81");
        assert_eq!(upwards(&links, child(2), 0, "").unwrap().from, "http://www.b.test");
        for bad in [A, "null", "not an origin", "ftp://b.test"] {
            assert!(upwards(&links, child(2), 0, bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_frame_without_a_document_neither_sends_nor_receives() {
        let ab = s(&[A]);
        let mut links = [link(top(), 2, &ab, B)];
        links[0].origin = None;
        assert!(upwards(&links, child(2), 0, "").is_none());
        assert!(downwards(&links, top(), 20, 200, 0, 0).is_none());
        links[0].route = None;
        assert!(upwards(&links, child(2), 0, "").is_none());
    }
}
