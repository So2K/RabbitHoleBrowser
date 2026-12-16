//! Where a touch drag scrolls (platform-independent so it is unit-tested
//! on the desktop; the gesture handling itself is in `android.rs`).
//!
//! Touch scrolling never dispatches `wheel` events, as in other mobile
//! browsers: scripts that cancel `wheel` (sliders, scroll locks) must not
//! stop a finger from scrolling, and a busy content thread must not delay
//! every finger move.

/// Clip the Android content rectangle to the current native surface.
/// Insets can be empty or stale during a keyboard or orientation change.
#[cfg(any(test, target_os = "android"))]
pub(super) fn window_rect(width: u32, height: u32, bounds: Option<(i32, i32, i32, i32)>) -> (i32, i32, i32, i32) {
    let full = (0, 0, width as i32, height as i32);
    let Some((l, t, r, b)) = bounds else { return full };
    let rect = (l.max(0), t.max(0), r.min(full.2), b.min(full.3));
    if rect.2.saturating_sub(rect.0) < 64 || rect.3.saturating_sub(rect.1) < 64 { full } else { rect }
}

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

/// Fling velocity decay time constant (seconds). The glide distance after
/// the finger lifts is about `velocity * FLING_TAU`; this is the one knob
/// for how far a flick coasts.
#[cfg(any(test, target_os = "android"))]
pub(crate) const FLING_TAU: f32 = 0.58;
/// Flings slower than this (physical px/s) stop, so the tail never creeps.
#[cfg(any(test, target_os = "android"))]
pub(crate) const FLING_MIN: f32 = 40.0;
/// A release must be at least this fast (physical px/s) to start a fling.
#[cfg(any(test, target_os = "android"))]
pub(crate) const FLING_START: f32 = FLING_MIN * 4.0;
/// Velocity cap (physical px/s): a glitchy sample burst never launches the
/// page across the whole document.
#[cfg(any(test, target_os = "android"))]
pub(crate) const FLING_MAX: f32 = 8000.0;
/// Samples older than this before the release do not count (seconds).
#[cfg(any(test, target_os = "android"))]
pub(crate) const FLING_WINDOW: f32 = 0.1;
/// A finger that rested this long before lifting does not fling (seconds).
#[cfg(any(test, target_os = "android"))]
pub(crate) const FLING_REST: f32 = 0.05;

/// Release velocity (physical px/s) from drag samples `(age, dx, dy)`: `age`
/// is the time in seconds before the release, `dx`/`dy` the step the finger
/// made at that moment, oldest first. A least-squares slope over the last
/// `FLING_WINDOW` seconds, so one noisy pair does not decide it; none when
/// the finger rested before lifting or there is too little to go on.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn fling_velocity(samples: &[(f32, f32, f32)]) -> Option<(f32, f32)> {
    let recent: Vec<_> = samples.iter().filter(|s| s.0 <= FLING_WINDOW).copied().collect();
    if recent.len() < 2 || recent.last().is_none_or(|s| s.0 > FLING_REST) {
        return None;
    }
    // Cumulative finger position at each sample time (t = -age).
    let (mut px, mut py) = (0.0f32, 0.0f32);
    let pts: Vec<(f32, f32, f32)> = recent.iter().map(|s| { px += s.1; py += s.2; (-s.0, px, py) }).collect();
    let n = pts.len() as f32;
    let mt = pts.iter().map(|p| p.0).sum::<f32>() / n;
    let var: f32 = pts.iter().map(|p| (p.0 - mt) * (p.0 - mt)).sum();
    if var < 1e-6 {
        return None;
    }
    let mx = pts.iter().map(|p| p.1).sum::<f32>() / n;
    let my = pts.iter().map(|p| p.2).sum::<f32>() / n;
    let vx = pts.iter().map(|p| (p.0 - mt) * (p.1 - mx)).sum::<f32>() / var;
    let vy = pts.iter().map(|p| (p.0 - mt) * (p.2 - my)).sum::<f32>() / var;
    let speed = vx.hypot(vy);
    if !speed.is_finite() || speed < FLING_START {
        return None;
    }
    let k = (FLING_MAX / speed).min(1.0);
    Some((vx * k, vy * k))
}

/// One fling tick of `dt` seconds: the distance to move this tick and the
/// velocity afterwards, or none once it has slowed below `FLING_MIN`.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn fling_step(v: (f32, f32), dt: f32) -> ((f32, f32), Option<(f32, f32)>) {
    let decay = (-dt / FLING_TAU).exp();
    let next = (v.0 * decay, v.1 * decay);
    ((v.0 * dt, v.1 * dt), (next.0.hypot(next.1) >= FLING_MIN).then_some(next))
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
    fn window_bounds_follow_the_keyboard_and_clip_after_rotation() {
        let above_keyboard = (0, 72, 1080, 1220);
        assert_eq!(window_rect(1080, 2340, Some(above_keyboard)), above_keyboard);
        assert_eq!(window_rect(2340, 1080, Some((60, -8, 2260, 2300))), (60, 0, 2260, 1080));
        assert_eq!(window_rect(2340, 1080, Some((0, 1100, 1080, 1220))), (0, 0, 2340, 1080));
        assert_eq!(window_rect(1080, 2340, None), (0, 0, 1080, 2340));
        assert_eq!(window_rect(0, 0, Some(above_keyboard)), (0, 0, 0, 0));
    }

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

    fn run_fling(mut v: (f32, f32), dt: f32) -> (f32, f32, f32) {
        let (mut dist, mut t) = (0.0, 0.0);
        loop {
            let (d, next) = fling_step(v, dt);
            dist += d.1;
            t += dt;
            match next {
                Some(n) if t < 30.0 => v = n,
                _ => return (dist, t, v.1),
            }
        }
    }

    #[test]
    fn fling_glides_about_velocity_times_tau_and_stops() {
        for v in [400.0f32, 1500.0, 4000.0] {
            let (dist, t, _) = run_fling((0.0, v), 0.008);
            let ideal = v * FLING_TAU;
            // Stopping at FLING_MIN drops only the tail: FLING_MIN * tau.
            assert!((dist - ideal).abs() <= FLING_MIN * FLING_TAU * 1.2 + ideal * 0.03, "v={v} dist={dist} ideal={ideal}");
            assert!(t < 6.0, "v={v} took {t}s");
        }
    }

    #[test]
    fn fling_distance_does_not_depend_on_the_frame_rate() {
        let a = run_fling((0.0, 2000.0), 0.008).0;
        let b = run_fling((0.0, 2000.0), 0.033).0;
        assert!((a - b).abs() < 2000.0 * FLING_TAU * 0.06, "{a} vs {b}");
    }

    #[test]
    fn fling_has_no_creeping_tail() {
        // The last tick before stopping moves under a pixel or so per frame.
        let (_, next) = fling_step((0.0, FLING_MIN * 1.01), 0.008);
        assert!(next.is_none() || next.unwrap().1 >= FLING_MIN);
        let (d, next) = fling_step((0.0, FLING_MIN * 0.99), 0.016);
        assert!(next.is_none() && d.1.abs() < 1.0);
        assert!(FLING_TAU >= 0.5);
    }

    /// Samples at a constant velocity `v` px/s every `every` ms for `span` ms.
    fn steady(v: f32, every: f32, span: f32, jitter: &[f32]) -> Vec<(f32, f32, f32)> {
        let n = (span / every) as usize;
        (0..=n).map(|i| (((n - i) as f32 * every) / 1000.0, 0.0, v * every / 1000.0 + jitter.get(i).copied().unwrap_or(0.0))).collect()
    }

    #[test]
    fn velocity_of_a_steady_swipe_is_recovered() {
        let (_, vy) = fling_velocity(&steady(-2000.0, 8.0, 90.0, &[])).unwrap();
        assert!((vy + 2000.0).abs() < 120.0, "{vy}");
    }

    #[test]
    fn velocity_survives_noisy_samples() {
        let jitter = [3.0, -4.0, 5.0, -3.0, 4.0, -5.0, 2.0, -2.0, 4.0, -4.0, 3.0, -1.0];
        let (_, vy) = fling_velocity(&steady(-2000.0, 8.0, 90.0, &jitter)).unwrap();
        assert!((vy + 2000.0).abs() < 400.0, "{vy}");
    }

    #[test]
    fn a_short_flick_still_flings() {
        // Three samples in 32 ms.
        let s = [(0.032, 0.0, -20.0), (0.016, 0.0, -24.0), (0.0, 0.0, -26.0)];
        let (_, vy) = fling_velocity(&s).unwrap();
        assert!(vy < -1000.0, "{vy}");
    }

    #[test]
    fn a_slow_drag_does_not_fling() {
        assert!(fling_velocity(&steady(80.0, 16.0, 100.0, &[])).is_none());
        assert!(fling_velocity(&[(0.0, 0.0, 1.0)]).is_none());
        assert!(fling_velocity(&[]).is_none());
    }

    #[test]
    fn a_finger_that_rested_before_lifting_does_not_fling() {
        let mut s = steady(-3000.0, 8.0, 40.0, &[]);
        for x in s.iter_mut() { x.0 += 0.07; }
        assert!(fling_velocity(&s).is_none());
    }

    #[test]
    fn absurd_velocities_are_capped() {
        let s = [(0.016, 0.0, -900.0), (0.0, 0.0, -900.0)];
        let (_, vy) = fling_velocity(&s).unwrap();
        assert!((vy.abs() - FLING_MAX).abs() < 1.0, "{vy}");
    }
}
