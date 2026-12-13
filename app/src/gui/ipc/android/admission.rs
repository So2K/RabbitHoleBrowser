//! Android services have a finite slot budget. Never add a second site to
//! a process to meet that budget. A replacement may borrow one spare slot
//! while the previous epoch drains its queued shutdown.

use super::{sites, Slot};

/// Android has no decision that adds a second grant to a renderer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    New,
    Reuse(usize),
    Replace(usize),
}

/// A draining binding still costs one slot until the old worker receives
/// Shutdown. It has no joinable site and no transferable active tab.
pub(super) fn retiring_slot() -> Slot {
    Slot { primary: None, keys: Vec::new(), tabs: 0 }
}

/// Main documents and embedded documents have independent budgets. Keep
/// processes from other page partitions in the count, but never let them
/// supply a site grant. Return indices in the original host list.
pub(super) fn select_partition(
    slots: &[(Option<u64>, Slot)],
    partition: Option<u64>,
    key: Option<&str>,
    limit: usize,
    owns_previous: impl Fn(usize) -> bool,
) -> Option<Choice> {
    let mut indices = Vec::new();
    let mut eligible = Vec::new();
    for (i, (owner, slot)) in slots.iter().enumerate() {
        if owner.is_some() != partition.is_some() {
            continue;
        }
        indices.push(i);
        eligible.push(if *owner == partition {
            Slot { primary: slot.primary.clone(), keys: slot.keys.clone(), tabs: slot.tabs }
        } else {
            retiring_slot()
        });
    }
    select(&eligible, key, limit, |i| owns_previous(indices[i])).map(|decision| match decision {
        Choice::Reuse(i) => Choice::Reuse(indices[i]),
        Choice::Replace(i) => Choice::Replace(indices[i]),
        Choice::New => Choice::New,
    })
}

/// The network stack allows 20 requests per chain. A new process starts
/// its own fetch loop, so cap handoffs in the browser as well.
pub(crate) fn handoffs(previous: u8, redirected: bool) -> Option<u8> {
    if !redirected {
        return Some(0);
    }
    previous.checked_add(1).filter(|n| *n < 20)
}

/// A renderer's primary site and the complete broker grant must both agree.
/// Keyless and opaque documents never reuse an existing service.
pub(super) fn select(
    slots: &[Slot],
    key: Option<&str>,
    limit: usize,
    owns_previous: impl Fn(usize) -> bool,
) -> Option<Choice> {
    if let Some(site) = key.filter(|s| !sites::is_opaque(s)) {
        if let Some(i) = slots
            .iter()
            .position(|s| s.primary.as_deref() == Some(site) && matches!(s.keys.as_slice(), [k] if k == site))
        {
            return Some(Choice::Reuse(i));
        }
    }
    if slots.len() < limit {
        return Some(Choice::New);
    }
    // At most one extra live process, for a tab leaving a dedicated process.
    // Never evict another tab or widen the departing renderer's authority.
    if slots.len() == limit {
        if let Some(i) = slots.iter().enumerate().position(|(i, s)| s.tabs == 1 && owns_previous(i)) {
            return Some(Choice::Replace(i));
        }
    }
    None
}

/// A real navigation sent through window.open or a named target must go
/// through the same browser-side site selection as an ordinary navigation.
/// Inherited blank documents and same-origin javascript: stay on their
/// existing, separately authorized path.
pub(super) fn route_context(current: Option<&str>, url: &rabbithole_engine::net::Url) -> bool {
    (url.is_http() || url.scheme == "data") && sites::navigation_swap(current, url, true).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rabbithole_engine::net::Url;

    fn slot(site: &str, tabs: usize) -> Slot {
        Slot { primary: Some(site.into()), keys: vec![site.into()], tabs }
    }

    #[test]
    fn embedded_sites_never_borrow_a_top_or_another_pages_grant() {
        let a = "https://a.test";
        let b = "https://b.test";
        let slots = [(Some(3), slot(a, 1)), (None, slot(a, 1)), (Some(4), slot(a, 1))];
        let choose = |partition, key, limit, prev| select_partition(&slots, partition, Some(key), limit, |i| i == prev);
        assert_eq!(choose(None, a, 1, 0), Some(Choice::Reuse(1)));
        assert_eq!(choose(None, b, 2, 0), Some(Choice::New));
        assert_eq!(choose(Some(3), a, 2, 1), Some(Choice::Reuse(0)));
        assert_eq!(choose(Some(4), a, 2, 1), Some(Choice::Reuse(2)));
        assert_eq!(choose(Some(5), a, 2, 0), None);
        assert_eq!(choose(Some(4), b, 2, 0), None);
        assert_eq!(choose(Some(4), b, 2, 2), Some(Choice::Replace(2)));
        assert_eq!(choose(None, b, 1, 2), None);
    }

    #[test]
    fn android_limit_never_expands_a_site_grant() {
        let a = "https://a.test";
        let b = "https://b.test";
        let mut slots = [slot(a, 2), slot(sites::INTERNAL, 1)];
        assert_eq!(select(&slots, Some(a), 2, |_| false), Some(Choice::Reuse(0)));
        assert_eq!(select(&slots, Some(sites::INTERNAL), 2, |_| false), Some(Choice::Reuse(1)));
        for key in [Some(b), Some(sites::OPAQUE), Some("opaque:8"), None] {
            assert_eq!(select(&slots, key, 2, |_| false), None);
            assert_eq!(select(&slots, key, 3, |_| false), Some(Choice::New));
        }
        slots[0].keys.push(b.into());
        assert_eq!(select(&slots, Some(a), 2, |_| false), None);
        assert_eq!(select(&slots, Some(b), 2, |_| false), None);
        assert_eq!(select(&[slot("opaque:8", 1)], Some("opaque:8"), 1, |_| false), None);
    }

    #[test]
    fn android_replacement_uses_one_spare_only_for_the_departing_sole_tab() {
        let slots = [slot("https://a.test", 1), slot("https://b.test", 2)];
        let target = Some("https://c.test");
        assert_eq!(select(&slots, target, 2, |i| i == 0), Some(Choice::Replace(0)));
        assert_eq!(select(&slots, target, 2, |i| i == 1), None);
        assert_eq!(select(&slots, target, 1, |_| true), None);
        assert_eq!(select(&slots, Some("https://b.test"), 2, |i| i == 0), Some(Choice::Reuse(1)));
        assert_eq!(select(&slots, Some(sites::INTERNAL), 2, |_| false), None);
    }

    #[test]
    fn retiring_renderer_cannot_be_rejoined_or_lend_another_slot() {
        let slots = [retiring_slot(), slot("https://b.test", 1), slot("https://c.test", 1)];
        assert_eq!(select(&slots, Some("https://a.test"), 2, |_| true), None);
        assert_eq!(select(&slots, Some("https://b.test"), 2, |_| false), Some(Choice::Reuse(1)));
        assert_eq!(select(&slots, None, 3, |i| i == 0), None);
    }

    #[test]
    fn android_handoffs_stop_before_another_fetch_and_reset_on_user_navigation() {
        let mut previous = handoffs(u8::MAX, false).unwrap();
        for n in 1..=19 {
            previous = handoffs(previous, true).unwrap();
            assert_eq!(previous, n);
        }
        assert_eq!(handoffs(previous, true), None);
        assert_eq!(handoffs(u8::MAX, true), None);
        assert_eq!(handoffs(previous, false), Some(0));
    }

    #[test]
    fn android_popup_target_changes_site_before_loading() {
        let route = |s| route_context(Some("https://a.test"), &Url::parse_absolute(s).unwrap());
        assert!(route("https://b.test/path"));
        assert!(route("http://a.test/path"));
        assert!(route("data:text/plain,document"));
        assert!(!route("https://a.test/same"));
        assert!(!route("about:blank"));
        assert!(!route("javascript:void(0)"));
    }
}
