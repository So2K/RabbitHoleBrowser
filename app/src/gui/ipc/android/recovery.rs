//! Only browser-selected reasons are suitable for the native recovery screen.
//! Never render exception text, URLs, OS descriptions or IPC strings.

pub const FULL: &str = "Site process limit reached";
pub const FREE_SITE: &str = "Close a tab from another site, then retry.";
pub const REDIRECTS: &str = "Too many redirects";
pub const SITE: &str = "Site change stopped";
pub const START: &str = "Isolation could not start";
pub const WORKER: &str = "Page task stopped";
pub const PROTOCOL: &str = "Page message rejected";
pub const DISCONNECTED: &str = "Page process disconnected";
const MEMORY: &str = "Android freed memory";
const NATIVE: &str = "Native page process crash";
const CRASH: &str = "Page service crashed";
const ANR: &str = "Page service unresponsive";

pub fn exit_label(reason: i32) -> &'static str {
    match reason {
        1 => MEMORY,
        2 => NATIVE,
        3 => CRASH,
        4 => ANR,
        _ => DISCONNECTED,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Notice {
    pub title: &'static str,
    pub hint: &'static str,
}

impl Notice {
    pub fn from_reason(reason: &str) -> Self {
        if reason == FULL {
            return Self { title: FULL, hint: FREE_SITE };
        }
        if reason == SITE {
            return Self { title: SITE, hint: "Go back or enter a new address." };
        }
        let title = [REDIRECTS, START, WORKER, PROTOCOL, DISCONNECTED, MEMORY, NATIVE, CRASH, ANR]
            .into_iter()
            .find(|&label| label == reason)
            .unwrap_or("Page process unavailable");
        Self { title, hint: "Tap Reload to try again." }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_uses_only_fixed_labels_and_explicit_memory_reason() {
        for value in [-1, 0, 2, 3, 4, 9] {
            assert_ne!(exit_label(value), MEMORY);
        }
        assert_eq!(exit_label(1), MEMORY);
        assert_eq!(exit_label(0), DISCONNECTED);
        assert_eq!(Notice::from_reason(WORKER).title, WORKER);
        assert_eq!(Notice::from_reason("crash at https://private.test").title, "Page process unavailable");
        assert_ne!(Notice::from_reason(&format!("page said {FULL}")), Notice::from_reason(FULL));
    }
}
