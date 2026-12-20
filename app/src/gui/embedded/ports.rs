//! Browser-owned endpoints for MessagePorts transferred across a site boundary.
//!
//! The ordinary Window message format carries no handles. A port packet in
//! frames.js uses a short line before its opaque clone. The sending renderer
//! names only its own ends. Rewrite the *whole* line after resolving the
//! Window route and checking both origins. A fresh receiving name never
//! aliases a local bridge or the end of a previous document's channel.

use super::{route::Plan, Route};
use rabbithole_engine::RemoteMessage;
use std::fmt::Write;
use std::sync::Arc;

const MAX_PACKET: usize = rabbithole_engine::MAX_REMOTE_MESSAGE;
const MAX_TRANSFER: usize = 32;
const MAX_LIVE: usize = 1024;
const MAX_CREATOR: usize = 256;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Local(u64, u64);

fn decimal(s: &str) -> Option<u64> {
    if s.len() > 20 || (s.starts_with('0') && s.len() != 1) || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

fn local(s: &str) -> Option<Local> {
    let (a, b) = s.strip_prefix('l')?.split_once(':')?;
    let namespace = decimal(a)?;
    (namespace != 0).then_some(Local(namespace, decimal(b)?))
}

/// A link is scoped to the two committed documents and the exact local
/// frames at either end. Hops are counted from the remote child, even for
/// a reply to a grandchild via event.source.
struct Link {
    creator: Route,
    peer: Route,
    frame: u64,
    hop: u32,
    from: String,
    to: String,
}

struct Channel {
    link: Arc<Link>,
    local: Local,
    remote: u64,
}

#[derive(Default)]
pub(super) struct Table {
    issued: u64,
    live: Vec<Channel>,
}

impl Table {
    pub(super) fn detach(&mut self, route: Route) {
        self.live.retain(|c| c.link.creator != route && c.link.peer != route);
    }

    /// The caller has already checked the sender, its budget, the route,
    /// the target origin and the receiving document. No state changes until
    /// the target and every new endpoint have been validated together.
    pub(super) fn relay(&mut self, sender: Route, plan: &Plan, msg: &mut RemoteMessage) -> Option<()> {
        if !msg.data.starts_with('@') { return Some(()); }
        let (header, data) = msg.data.strip_prefix("@s")?.split_once('\n')?;
        if header.len() > (MAX_TRANSFER + 1) * 43 || msg.data.len() > MAX_PACKET { return None; }
        let hop = if msg.id == 0 { msg.hop } else { plan.hop };
        let mut names = header.split(',');
        let target = names.next()?;
        let mut out = String::from("@d");
        let index = if target.is_empty() {
            None
        } else {
            let i = if let Some(number) = target.strip_prefix('r') {
                let name = decimal(number)?;
                let i = self.live.iter().position(|c| c.remote == name)?;
                let c = &self.live[i];
                let l = &c.link;
                if l.peer != sender || l.creator != plan.dest || l.from != plan.to || l.to != plan.from { return None; }
                write!(out, "l{}:{}", c.local.0, c.local.1).ok()?;
                i
            } else {
                let name = local(target)?;
                let i = self.live.iter().position(|c| c.link.creator == sender && c.local == name)?;
                let c = &self.live[i];
                let l = &c.link;
                if l.peer != plan.dest || l.from != plan.from || l.to != plan.to { return None; }
                write!(out, "r{}", c.remote).ok()?;
                i
            };
            let l = &self.live[i].link;
            if l.hop != hop || l.frame != msg.frame { return None; }
            Some(i)
        };
        let mut fresh = Vec::new();
        for field in names {
            if fresh.len() == MAX_TRANSFER { return None; }
            let name = local(field)?;
            if fresh.contains(&name) || self.live.iter().any(|c| c.link.creator == sender && c.local == name) {
                return None;
            }
            fresh.push(name);
            write!(out, ",r{}", self.issued.checked_add(fresh.len() as u64)?).ok()?;
        }
        // An empty clone is reserved for an endpoint closure. Even an
        // empty string or undefined has a nonempty structured clone.
        if data.is_empty() {
            if !fresh.is_empty() { return None; }
            self.live.swap_remove(index?);
        } else {
            if out.len() + 1 + data.len() > MAX_PACKET { return None; }
            if !fresh.is_empty() {
                if self.live.len() + fresh.len() > MAX_LIVE
                    || self.live.iter().filter(|c| c.link.creator == sender).count() + fresh.len() > MAX_CREATOR {
                    return None;
                }
                let link = Arc::new(Link {
                    creator: sender, peer: plan.dest, hop, frame: msg.frame,
                    from: plan.from.clone(), to: plan.to.clone(),
                });
                for local in fresh {
                    self.issued += 1;
                    self.live.push(Channel { link: link.clone(), local, remote: self.issued });
                }
            } else if index.is_none() {
                return None;
            }
        }
        out.push('\n');
        out.push_str(data);
        msg.data = out;
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TOP: Route = Route { tab: 1, epoch: 1 };
    const CHILD: Route = Route { tab: 2, epoch: 2 };
    const OTHER: Route = Route { tab: 3, epoch: 3 };

    fn relay(table: &mut Table, from: Route, to: Route, hop: u32, frame: u64, data: &str) -> Option<String> {
        let upwards = from != TOP;
        let origin = |r| if r == TOP { "https://a.test" } else { "https://b.test" };
        let plan = Plan {
            dest: to, id: u64::from(upwards), navigation: u64::from(upwards), hop: if upwards { 0 } else { hop },
            desc: 0, proof: 0, from: origin(from).into(), to: origin(to).into(),
        };
        let mut msg = RemoteMessage { id: u64::from(!upwards), hop: if upwards { hop } else { 0 }, frame,
            data: data.to_owned(), ..Default::default() };
        table.relay(from, &plan, &mut msg)?;
        Some(msg.data)
    }

    #[test]
    fn peers_with_identical_local_names_have_separate_channels_and_close_in_order() {
        let mut t = Table::default();
        for (c, incoming) in [(CHILD, "@d,r1\n41"), (OTHER, "@d,r2\n41")] {
            assert_eq!(relay(&mut t, c, TOP, 2, 8, "@s,l1:0\n41").as_deref(), Some(incoming));
        }
        assert_eq!(relay(&mut t, TOP, CHILD, 2, 8, "@sr1,l1:0\n42").as_deref(), Some("@dl1:0,r3\n42"));
        assert_eq!(relay(&mut t, CHILD, TOP, 2, 8, "@sr3\n43").as_deref(), Some("@dl1:0\n43"));
        assert_eq!(relay(&mut t, TOP, CHILD, 2, 8, "@sr1\n").as_deref(), Some("@dl1:0\n"));
        assert!(relay(&mut t, CHILD, TOP, 2, 8, "@sl1:0\n1").is_none());
        t.detach(CHILD);
        assert!(relay(&mut t, CHILD, TOP, 2, 8, "@sr3\n1").is_none());
        assert_eq!(relay(&mut t, OTHER, TOP, 2, 8, "@sl1:0\n1").as_deref(), Some("@dr2\n1"));
        assert_eq!(t.live.len(), 1);
    }

    #[test]
    fn channels_require_the_original_frame_document_and_direction() {
        let mut t = Table::default();
        let new = Route { epoch: 3, ..CHILD };
        assert_eq!(relay(&mut t, CHILD, TOP, 1, 0, "@s,l1:0\n42").as_deref(), Some("@d,r1\n42"));
        for (a, b, hop, f, data) in [
            (CHILD, TOP, 1, 0, "@sr1\n0"),
            (OTHER, TOP, 1, 0, "@sl1:0\n0"),
            (new, TOP, 1, 0, "@sl1:0\n0"),
            (TOP, new, 1, 0, "@sr1\n0"),
            (TOP, OTHER, 1, 0, "@sr1\n0"),
            (TOP, CHILD, 0, 0, "@sr1\n0"),
            (TOP, CHILD, 1, 1, "@sr1\n0"),
            (TOP, CHILD, 1, 0, "@sl1:0\n0"),
        ] {
            assert!(relay(&mut t, a, b, hop, f, data).is_none());
        }
        assert_eq!(t.live.len(), 1);
    }

    #[test]
    fn malformed_or_oversized_transfers_leave_the_table_unchanged() {
        let mut t = Table::default();
        let big = format!("@s{}\n1", (0..=MAX_TRANSFER).map(|i| format!(",l5:{i}")).collect::<String>());
        for packet in ["@d,r1\n1", "@s\n0", "@s,l1:0\n", "@s,l1:0,l1:0\n1", "@s,l00:1\n1",
                       "@s,l0:8\n42", "@s,r1\n1", "@s,l1:1,\n0", "@s,x\n42", &big] {
            assert!(relay(&mut t, CHILD, TOP, 0, 0, packet).is_none(), "{packet}");
        }
        assert_eq!(t.issued, 0);
        t.issued = u64::MAX - 1;
        assert!(relay(&mut t, CHILD, TOP, 0, 0, "@s,l1:0,l1:1\n42").is_none());
        assert!(t.live.is_empty());
        assert!(relay(&mut t, CHILD, TOP, 0, 0, "@s,l1:0\n42").is_some());
        assert!(relay(&mut t, CHILD, TOP, 0, 0, "@s,l1:1\n42").is_none());
        assert_eq!(t.live.len(), 1);
    }

    #[test]
    fn packets_up_to_the_message_limit_pass_and_larger_ones_are_refused() {
        let mut t = Table::default();
        let big = format!("@s,l1:0\n{}", "x".repeat(1 << 20));
        assert!(relay(&mut t, CHILD, TOP, 0, 0, &big).is_some_and(|d| d.starts_with("@d,r1\n") && d.len() == big.len() - 2));
        // The delivery header "@dl1:0" is two bytes longer than "@sr1".
        let reply = format!("@sr1\n{}", "y".repeat(MAX_PACKET - 7));
        assert_eq!(relay(&mut t, TOP, CHILD, 0, 0, &reply).map(|d| d.len()), Some(MAX_PACKET));
        let over = format!("@sr1\n{}", "y".repeat(MAX_PACKET - 6));
        assert!(relay(&mut t, TOP, CHILD, 0, 0, &over).is_none());
        assert_eq!(t.live.len(), 1);
    }

    #[test]
    fn both_live_origins_must_still_match_on_every_packet() {
        let mut table = Table::default();
        let reply = "@sr1\n42";
        assert!(relay(&mut table, CHILD, TOP, 1, 0, "@s,l1:0\n1").is_some());
        for (from, to) in [("https://a.test", "https://x.test"), ("https://x.test", "https://b.test")] {
            let plan = Plan {
                dest: CHILD, id: 0, navigation: 0, hop: 1, desc: 0, proof: 0, from: from.into(), to: to.into(),
            };
            let mut msg = RemoteMessage { id: 1, data: reply.into(), ..Default::default() };
            assert!(table.relay(TOP, &plan, &mut msg).is_none());
        }
        assert_eq!(relay(&mut table, TOP, CHILD, 1, 0, reply).as_deref(), Some("@dl1:0\n42"));
    }

    #[test]
    fn quotas_are_transactional_and_scoped_to_the_creator() {
        let mut t = Table::default();
        let packet = |first: usize| format!("@s{}\n0",
            (first..first + MAX_TRANSFER).map(|i| format!(",l5:{i}")).collect::<String>());
        for i in (0..MAX_CREATOR).step_by(MAX_TRANSFER) {
            assert!(relay(&mut t, CHILD, TOP, 0, 0, &packet(i)).is_some());
        }
        assert!(relay(&mut t, CHILD, TOP, 0, 0, &packet(MAX_CREATOR)).is_none());
        assert_eq!((t.issued, t.live.len()), (MAX_CREATOR as u64, MAX_CREATOR));
        assert!(relay(&mut t, OTHER, TOP, 0, 0, &packet(0)).is_some());
        assert!(relay(&mut t, TOP, CHILD, 0, 0, "@sr1\n").is_some());
        assert!(relay(&mut t, CHILD, TOP, 0, 0, "@s,l5:999\n0").is_some());
        t.detach(CHILD);
        assert_eq!(t.live.len(), MAX_TRANSFER);
        t.detach(TOP);
        assert!(t.live.is_empty());
    }
}
