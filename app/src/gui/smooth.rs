//! Smooth scrolling: wheel notches and scroll keys pull the page towards a
//! target like a critically damped spring. It never overshoots a target that
//! moves away, and new input keeps the speed the page already has, so a
//! spinning wheel is one motion instead of a row of small ones.

use std::time::{Duration, Instant};

/// Stiffness (1/s): nine tenths of the way in about 130 ms.
const OMEGA: f32 = 30.0;
/// Closer than this (CSS px) the page is there.
const REST: f32 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollAnim {
    from: (f32, f32),
    /// Speed at the start, px/s.
    speed: (f32, f32),
    pub target: (f32, f32),
    start: Instant,
}

/// Distance to the target and speed after `t` seconds, from distance `a` and speed `v`.
fn spring(a: f32, v: f32, t: f32) -> (f32, f32) {
    let b = v + OMEGA * a;
    let e = (-OMEGA * t).exp();
    ((a + b * t) * e, (b - OMEGA * (a + b * t)) * e)
}

impl ScrollAnim {
    pub fn new(from: (f32, f32), target: (f32, f32), now: Instant) -> ScrollAnim {
        ScrollAnim { from, speed: (0.0, 0.0), target, start: now }
    }

    /// Distances to the target and speeds at `now`, per axis.
    fn state(&self, now: Instant) -> [(f32, f32); 2] {
        let t = now.saturating_duration_since(self.start).as_secs_f32();
        [spring(self.from.0 - self.target.0, self.speed.0, t), spring(self.from.1 - self.target.1, self.speed.1, t)]
    }

    /// Position at `now`.
    pub fn position(&self, now: Instant) -> (f32, f32) {
        if self.done(now) {
            return self.target;
        }
        let [x, y] = self.state(now);
        (self.target.0 + x.0, self.target.1 + y.0)
    }

    pub fn done(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.start) > Duration::from_secs(2) || self.state(now).iter().all(|(d, v)| d.abs() < REST && v.abs() < REST * OMEGA)
    }

    /// Add more scroll while animating: continue from the current position
    /// and speed towards the accumulated target.
    pub fn retarget(&mut self, delta: (f32, f32), now: Instant) {
        let from = self.position(now);
        let [x, y] = self.state(now);
        *self = ScrollAnim { from, speed: (x.1, y.1), target: (self.target.0 + delta.0, self.target.1 + delta.1), start: now };
    }

    /// Keep the target inside the scrollable range.
    pub fn clamp_target(&mut self, min_x: f32, max: (f32, f32)) {
        self.target = (self.target.0.clamp(min_x.min(0.0), max.0.max(0.0)), self.target.1.clamp(0.0, max.1.max(0.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn settles_on_the_target_without_overshoot() {
        let t0 = Instant::now();
        let a = ScrollAnim::new((0.0, 0.0), (0.0, 100.0), t0);
        assert_eq!(a.position(t0), (0.0, 0.0));
        let mut last = 0.0;
        for i in 1..600 {
            let y = a.position(t0 + MS * i).1;
            assert!(y >= last && y <= 100.0, "{i} ms: {last} -> {y}");
            last = y;
        }
        assert!((85.0..95.0).contains(&a.position(t0 + MS * 130).1));
        assert_eq!(a.position(t0 + MS * 600), (0.0, 100.0));
        assert!(a.done(t0 + MS * 600) && !a.done(t0));
    }

    #[test]
    fn new_input_keeps_position_and_speed() {
        let (t0, t1) = (Instant::now(), 40 * MS);
        let mut a = ScrollAnim::new((0.0, 0.0), (0.0, 100.0), t0);
        let speed = |a: &ScrollAnim, t: Duration| (a.position(t0 + t + MS).1 - a.position(t0 + t).1) * 1000.0;
        let (before, at) = (speed(&a, t1 - MS), a.position(t0 + t1).1);
        a.retarget((0.0, 100.0), t0 + t1);
        assert_eq!(a.target, (0.0, 200.0));
        assert!((a.position(t0 + t1).1 - at).abs() < 0.01);
        let after = speed(&a, t1);
        assert!((after - before).abs() < before * 0.2, "{before} -> {after}");
        a.clamp_target(0.0, (0.0, 150.0));
        assert_eq!(a.target, (0.0, 150.0));
    }
}
