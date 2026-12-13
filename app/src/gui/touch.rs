//! Where a touch drag scrolls (platform-independent so it is unit-tested
//! on the desktop; the gesture handling itself is in `android.rs`).
//!
//! Touch scrolling never dispatches `wheel` events, as in other mobile
//! browsers: scripts that cancel `wheel` (sliders, scroll locks) must not
//! stop a finger from scrolling, and a busy content thread must not delay
//! every finger move.

/// The path a touch drag or fling takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TouchRoute {
    /// The viewport scrolls on the UI side.
    #[default]
    Page,
    /// An inner scroll container scrolls on the content thread
    /// (`ToContent::TouchScroll`), chaining to the page at its end.
    Content,
    /// A popup owns this gesture. Its rows follow physical finger motion.
    Popup,
}

impl TouchRoute {
    pub fn name(self) -> &'static str {
        match self {
            TouchRoute::Page => "page",
            TouchRoute::Content => "content",
            TouchRoute::Popup => "popup",
        }
    }
}

/// Route of a drag that starts over the page. `over_container`: a scroll
/// container under the finger can scroll along the drag's dominant axis
/// (one that only overflows the other way does not count). A page-wide
/// `wheel` listener plays no part in it.
pub fn touch_route(over_popup: bool, over_container: bool) -> TouchRoute {
    if over_popup {
        TouchRoute::Popup
    } else if over_container {
        TouchRoute::Content
    } else {
        TouchRoute::Page
    }
}

/// Latch the dominant axis for an embedded scroll. A small off-axis
/// remainder must not move the enclosing page during a vertical gesture.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn frame_step(vertical: bool, dx: f32, dy: f32) -> (f32, f32) {
    if vertical { (0.0, dy) } else { (dx, 0.0) }
}

/// Does a step handed back by the content thread latch the rest of the
/// gesture to the page? Only while a drag or fling runs (on the page
/// route a step can only be one still in flight after the latch); a popup
/// never hands motion to the underlying page.
pub fn chains_to_page(route: TouchRoute, gesture_active: bool) -> bool {
    route != TouchRoute::Popup && gesture_active
}

/// A flattened Android frame stays at the position it was painted for.
/// When the two scroll offsets differ by a device pixel a page action
/// could land on a different link from the one visible on screen.
pub fn stale_scroll(held: bool, painted: (f32, f32), current: (f32, f32), scale: f32) -> bool {
    held && (((painted.0 - current.0) * scale).round() != 0.0 || ((painted.1 - current.1) * scale).round() != 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_drag_does_not_chain_due_to_finger_drift() {
        assert_eq!(frame_step(true, 3.0, -228.0), (0.0, -228.0));
        assert_eq!(frame_step(false, -80.0, 0.3), (-80.0, 0.0));
    }

    #[test]
    fn only_a_visibly_stale_flattened_frame_blocks_page_input() {
        let at = (1.0, 250.0);
        assert!(!stale_scroll(false, at, (1.0, 320.0), 2.0));
        assert!(!stale_scroll(true, at, at, 2.0));
        assert!(!stale_scroll(true, at, (1.1, 250.1), 2.0));
        assert!(stale_scroll(true, at, (1.0, 249.5), 2.0));
        assert!(stale_scroll(true, at, (1.5, 250.0), 2.0));
    }

    #[test]
    fn chaining_latches_active_gestures() {
        assert!(chains_to_page(TouchRoute::Content, true));
        assert!(!chains_to_page(TouchRoute::Content, false));
        assert!(chains_to_page(TouchRoute::Page, true));
        assert!(!chains_to_page(TouchRoute::Page, false));
        assert!(!chains_to_page(TouchRoute::Popup, true));
    }

    #[test]
    fn routes() {
        assert_eq!(touch_route(false, false), TouchRoute::Page);
        assert_eq!(touch_route(false, true), TouchRoute::Content);
        assert_eq!(touch_route(true, false), TouchRoute::Popup);
        assert_eq!(touch_route(true, true), TouchRoute::Popup);
        assert_eq!(TouchRoute::Content.name(), "content");
    }
}
