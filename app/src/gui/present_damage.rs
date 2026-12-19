//! Window damage for presenting only what changed (`RH_TILES=1`, off with
//! `RH_TILES_NO_DAMAGE=1`; Android: opt-in with `debug.rabbithole.tiles` and
//! `debug.rabbithole.ton_damage`).
//!
//! The UI repaints its whole canvas every redraw, so what changed is found
//! by comparing the new canvas with the one presented before it: the
//! damage is the bounding box of the pixels that differ, and the copy to
//! the window (and, on Android, the swizzle) covers only that box. The
//! pixels shown are those of a full present by construction. Anything the
//! tracker cannot vouch for (a new size, a new geometry, no previous
//! canvas) is reported as the whole canvas.

#![allow(dead_code)]

/// A rectangle of canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DRect {
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
}

impl DRect {
    pub fn right(&self) -> usize { self.x + self.w }
    pub fn bottom(&self) -> usize { self.y + self.h }
    pub fn is_empty(&self) -> bool { self.w == 0 || self.h == 0 }

    /// The smallest rectangle holding both (an empty one adds nothing).
    pub fn union(self, other: DRect) -> DRect {
        if self.is_empty() { return other; }
        if other.is_empty() { return self; }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        DRect { x, y, w: self.right().max(other.right()) - x, h: self.bottom().max(other.bottom()) - y }
    }
}

/// `None` is the whole canvas; a rectangle is all that changed.
pub(crate) type Damage = Option<DRect>;

/// The union of two damages (the whole canvas if either is).
pub(crate) fn union(a: Damage, b: Damage) -> Damage {
    Some(a?.union(b?))
}

/// Whether presenting with damage is on. On Android it is opt-in
/// (`debug.rabbithole.ton_damage` = 1): on the A50 a dirty rectangle made
/// `ANativeWindow_lock` cost about 5 ms more per frame than the swizzle it saved.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    #[cfg(target_os = "android")]
    let on = || rabbithole_engine::tiles::opt_in("DAMAGE");
    #[cfg(not(target_os = "android"))]
    let on = || rabbithole_engine::tiles::feature("DAMAGE");
    *ON.get_or_init(on)
}

/// The last canvas handed to the window, to compare the next one with.
#[derive(Default)]
pub(crate) struct DamageTracker {
    prev: Vec<u32>,
    size: (usize, usize),
    key: u64,
    /// The last diff left the page rows out (the GPU drew them).
    skipped: bool,
}

impl DamageTracker {
    /// Forget the previous canvas: the next damage is the whole canvas.
    pub fn reset(&mut self) {
        self.prev.clear();
    }

    /// Compare `cur` (`w` x `h`) with the previous canvas, remember it, and
    /// return what changed. `key` stands for everything besides the pixels
    /// that places them in the window (origin, surface size, background):
    /// when it changes, the answer is the whole canvas.
    pub fn diff(&mut self, cur: &[u32], w: usize, h: usize, key: u64) -> Damage {
        self.diff_skipping(cur, w, h, key, None)
    }

    /// Like [`DamageTracker::diff`], with the canvas rows `skip` (top, bottom)
    /// left out: the GPU draws them from elsewhere and the canvas holds
    /// nothing worth comparing there. A change between skipping and not
    /// skipping answers with the whole canvas.
    pub fn diff_skipping(&mut self, cur: &[u32], w: usize, h: usize, key: u64, skip: Option<(usize, usize)>) -> Damage {
        if cur.len() != w * h || w == 0 || h == 0 {
            self.reset();
            return None;
        }
        let skip = skip.map(|(a, b)| (a.min(h), b.min(h))).filter(|(a, b)| a < b);
        if self.skipped != skip.is_some() {
            self.skipped = skip.is_some();
            self.prev.clear();
        }
        if self.prev.len() != cur.len() || self.size != (w, h) || self.key != key {
            self.prev.clear();
            self.prev.extend_from_slice(cur);
            self.size = (w, h);
            self.key = key;
            return None;
        }
        let left_out = |y: usize| skip.is_some_and(|(a, b)| (a..b).contains(&y));
        let same = |y: usize| left_out(y) || self.prev[y * w..(y + 1) * w] == cur[y * w..(y + 1) * w];
        let Some(top) = (0..h).find(|&y| !same(y)) else {
            return Some(DRect { x: 0, y: 0, w: 0, h: 0 });
        };
        let bottom = (top..h).rev().find(|&y| !same(y)).unwrap_or(top);
        let (mut x0, mut x1) = (w, 0);
        for y in (top..=bottom).filter(|&y| !left_out(y)) {
            let (a, b) = (&self.prev[y * w..(y + 1) * w], &cur[y * w..(y + 1) * w]);
            if let Some(first) = a.iter().zip(b).position(|(p, c)| p != c) {
                let last = a.iter().zip(b).rposition(|(p, c)| p != c).unwrap_or(first);
                x0 = x0.min(first);
                x1 = x1.max(last + 1);
            }
        }
        for y in (top..=bottom).filter(|&y| !left_out(y)) {
            self.prev[y * w + x0..y * w + x1].copy_from_slice(&cur[y * w + x0..y * w + x1]);
        }
        Some(DRect { x: x0, y: top, w: x1 - x0, h: bottom + 1 - top })
    }
}

/// Write `region` (window pixels: left, top, right, bottom) of an Android
/// window buffer of `stride` pixels per row: `convert`ed canvas pixels
/// where the canvas (`cw` x `ch` at `origin`) covers the window, `bg`
/// elsewhere. The window is `full` pixels. With the whole window as the
/// region this is the full present.
#[allow(clippy::too_many_arguments)]
pub(crate) fn compose_region(dst: &mut [u32], stride: usize, full: (usize, usize), region: (usize, usize, usize, usize), canvas: &[u32], cw: usize, ch: usize, origin: (usize, usize), bg: u32, convert: fn(u32) -> u32) {
    let (fw, fh) = full;
    let (l, t, r, b) = (region.0.min(fw), region.1.min(fh), region.2.min(fw), region.3.min(fh));
    if l >= r {
        return;
    }
    // The window columns the canvas covers.
    let cov_l = origin.0.min(fw);
    let cov_r = (origin.0 + cw).min(fw);
    for y in t..b {
        let row = &mut dst[y * stride..y * stride + fw];
        match y.checked_sub(origin.1).filter(|c| *c < ch) {
            Some(cy) => {
                let (a, z) = (l.max(cov_l), r.min(cov_r));
                if a >= z {
                    row[l..r].fill(bg);
                    continue;
                }
                row[l..a].fill(bg);
                for (d, &s) in row[a..z].iter_mut().zip(&canvas[cy * cw + (a - origin.0)..cy * cw + (z - origin.0)]) {
                    *d = convert(s);
                }
                row[z..r].fill(bg);
            }
            None => row[l..r].fill(bg),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swz(p: u32) -> u32 { (p.swap_bytes() >> 8) | 0xff00_0000 }

    fn lcg(seed: &mut u64) -> u32 {
        *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (*seed >> 33) as u32
    }

    #[test]
    fn diff_finds_the_changed_box_and_remembers_it() {
        let (w, h) = (10, 8);
        let mut t = DamageTracker::default();
        let mut c = vec![1u32; w * h];
        assert_eq!(t.diff(&c, w, h, 0), None, "no previous canvas");
        assert_eq!(t.diff(&c, w, h, 0), Some(DRect { x: 0, y: 0, w: 0, h: 0 }));
        c[2 * w + 3] = 9;
        c[5 * w + 7] = 9;
        assert_eq!(t.diff(&c, w, h, 0), Some(DRect { x: 3, y: 2, w: 5, h: 4 }));
        assert_eq!(t.diff(&c, w, h, 0), Some(DRect { x: 0, y: 0, w: 0, h: 0 }), "remembered");
        assert_eq!(t.diff(&c, w, h, 1), None, "a new key is the whole canvas");
        let big = vec![2u32; 12 * 8];
        assert_eq!(t.diff(&big, 12, 8, 1), None, "a new size too");
    }

    #[test]
    fn union_ignores_empty_and_whole() {
        let a = DRect { x: 1, y: 1, w: 2, h: 2 };
        let e = DRect { x: 0, y: 0, w: 0, h: 0 };
        assert_eq!(a.union(e), a);
        assert_eq!(e.union(a), a);
        assert_eq!(a.union(DRect { x: 5, y: 0, w: 1, h: 1 }), DRect { x: 1, y: 0, w: 5, h: 3 });
        assert_eq!(union(Some(a), None), None);
    }

    /// A damage-only present, over a window that keeps what it holds, shows
    /// the same pixels as a full present of every frame.
    #[test]
    fn damage_presents_match_full_presents() {
        let mut seed = 7u64;
        // A window of 40 x 30 with the canvas 30 x 20 at (5, 6), as on a phone
        // below a status bar; the stride has padding.
        let (fw, fh, cw, ch, origin, stride) = (40usize, 30usize, 30usize, 20usize, (5usize, 6usize), 44usize);
        let bg = 0x00ab_cdef;
        let mut canvas = vec![0x0011_2233u32; cw * ch];
        let mut tracker = DamageTracker::default();
        let mut shown = vec![0u32; stride * fh];
        let mut full_shown = vec![0u32; stride * fh];
        let mut copied = 0usize;
        for step in 0..200 {
            // Mutate a random box of the canvas (sometimes nothing, sometimes all).
            match step % 7 {
                0 => {}
                6 => for p in canvas.iter_mut() { *p = lcg(&mut seed) & 0xffffff },
                _ => {
                    let (x, y) = (lcg(&mut seed) as usize % cw, lcg(&mut seed) as usize % ch);
                    let (bw, bh) = (1 + lcg(&mut seed) as usize % (cw - x), 1 + lcg(&mut seed) as usize % (ch - y));
                    let v = lcg(&mut seed) & 0xffffff;
                    for yy in y..y + bh { for xx in x..x + bw { canvas[yy * cw + xx] = v; } }
                }
            }
            compose_region(&mut full_shown, stride, (fw, fh), (0, 0, fw, fh), &canvas, cw, ch, origin, bg, swz);
            let damage = tracker.diff(&canvas, cw, ch, 3);
            let region = match damage {
                None => (0, 0, fw, fh),
                Some(d) => (origin.0 + d.x, origin.1 + d.y, origin.0 + d.right(), origin.1 + d.bottom()),
            };
            copied += (region.2 - region.0) * (region.3 - region.1);
            compose_region(&mut shown, stride, (fw, fh), region, &canvas, cw, ch, origin, bg, swz);
            assert_eq!(shown, full_shown, "step {step}");
        }
        assert!(copied < 200 * fw * fh, "damage presents copy less than full ones");
    }
}
