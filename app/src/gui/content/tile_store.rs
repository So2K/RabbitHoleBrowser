//! The UI's view of a tab's tiles: which generation of each tile it holds,
//! what changed with each frame, and the window damage that follows.
//!
//! Frames are self-contained (they list the pixels of every tile of their
//! window), so presenting does not read the store. The store exists to say
//! what is new: a tile whose generation differs from the one held is
//! `changed`, and only its rectangle needs to be drawn again. Frames that
//! arrive faster than the window redraws are merged by [`TileDamage`]: the
//! changes of a frame the window never showed are still damage.

use super::tiles::{tile_rect, LayerTree, TileData, TileKey, TiledFrame, TILE_BYTES};
use std::collections::HashMap;
use std::sync::Arc;

/// What one frame changed.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Delta {
    /// Tiles with pixels or a colour of a generation the store lacked.
    pub changed: Vec<TileKey>,
    /// Tiles at the generation the store holds (sent again or `Unchanged`).
    pub unchanged: u32,
    /// Tiles the store held that the frame no longer covers.
    pub evicted: u32,
    /// Pixel bytes of the changed tiles.
    pub bytes: usize,
    /// The layer tree is not the one of the frame before (scale, layers).
    pub tree_changed: bool,
}

#[derive(Default)]
pub struct TileStore {
    gens: HashMap<TileKey, u64>,
    tree: Option<Arc<LayerTree>>,
    /// Frames applied, tiles changed and left alone, bytes of changed tiles
    /// over the life of the store (diagnostics).
    pub totals: Totals,
    /// Counts the times the store was forgotten: what a generation means
    /// (the tab's tiles restarted) changes with it.
    pub epoch: u64,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Totals {
    pub frames: u64,
    pub changed: u64,
    pub unchanged: u64,
    pub bytes: u64,
}

impl TileStore {
    pub fn new() -> TileStore {
        TileStore::default()
    }

    pub fn len(&self) -> usize {
        self.gens.len()
    }

    pub fn forget(&mut self) {
        self.gens.clear();
        self.tree = None;
        self.epoch += 1;
    }

    /// Take a frame's tiles: what is new is returned, what the frame does
    /// not cover is dropped.
    pub fn apply(&mut self, frame: &TiledFrame) -> Delta {
        let mut d = Delta { tree_changed: !self.tree.as_ref().is_some_and(|t| same_tree(t, &frame.tree)), ..Delta::default() };
        if d.tree_changed && self.tree.as_ref().is_some_and(|t| t.scale != frame.tree.scale || t.layers.len() != frame.tree.layers.len()) {
            // Another scale or another set of layers: nothing held is good.
            self.gens.clear();
        }
        for u in &frame.updates {
            match &u.data {
                TileData::Unchanged => d.unchanged += 1,
                data => {
                    if self.gens.get(&u.key) == Some(&u.gen) {
                        d.unchanged += 1;
                    } else {
                        self.gens.insert(u.key, u.gen);
                        d.changed.push(u.key);
                        if matches!(data, TileData::Pixels(_)) {
                            d.bytes += TILE_BYTES;
                        }
                    }
                }
            }
        }
        {
            let keep: std::collections::HashSet<TileKey> = frame.updates.iter().map(|u| u.key).collect();
            let before = self.gens.len();
            self.gens.retain(|k, _| keep.contains(k));
            d.evicted = (before - self.gens.len()) as u32;
        }
        self.tree = Some(frame.tree.clone());
        self.totals.frames += 1;
        self.totals.changed += d.changed.len() as u64;
        self.totals.unchanged += d.unchanged as u64;
        self.totals.bytes += d.bytes as u64;
        d
    }
}

fn same_tree(a: &Arc<LayerTree>, b: &Arc<LayerTree>) -> bool {
    Arc::ptr_eq(a, b) || (a.scale == b.scale && a.layers.len() == b.layers.len() && a.background == b.background)
}

/// A page-device rectangle (left, top, right, bottom).
pub type DevRect = (i32, i32, i32, i32);

/// Most changed rectangles kept before the damage is the whole page area.
const MAX_RECTS: usize = 96;

/// Damage since the window last showed the page, from tile changes: the
/// rectangles (page device px) of tiles that changed in frames the window
/// has not drawn, or `full` when anything besides tiles may have changed
/// (a scroll, a zoom, a frame of another kind).
#[derive(Debug, Clone, PartialEq)]
pub struct TileDamage {
    pub rects: Vec<DevRect>,
    pub full: bool,
    /// How the window last showed the page: scroll and scale.
    shown: Option<((f32, f32), f32)>,
}

impl Default for TileDamage {
    fn default() -> TileDamage {
        TileDamage { rects: Vec::new(), full: true, shown: None }
    }
}

impl TileDamage {
    /// Merge the changes of a frame (a frame dropped before the window
    /// drew it still counts).
    pub fn add(&mut self, delta: &Delta) {
        if delta.tree_changed {
            self.full = true;
        }
        for k in &delta.changed {
            let r = tile_rect(*k);
            self.rects.push((r.x as i32, r.y as i32, (r.x + r.w) as i32, (r.y + r.h) as i32));
        }
        if self.rects.len() > MAX_RECTS {
            self.full = true;
        }
        if self.full {
            self.rects.clear();
        }
    }

    /// Page-device rectangles (left, top, right, bottom) the window must draw
    /// again though no tile changed (an animated layer moved or faded).
    pub fn add_rects(&mut self, rects: Vec<DevRect>) {
        self.rects.extend(rects);
        if self.rects.len() > MAX_RECTS {
            self.full = true;
        }
        if self.full {
            self.rects.clear();
        }
    }

    /// A frame without tiles (or no frame): the damage is not known.
    pub fn unknown(&mut self) {
        self.full = true;
        self.rects.clear();
    }

    /// The window is about to show the page at `scroll` and `scale`, with
    /// the page placed by `origin` (device px of the window). The damage in
    /// window pixels as (left, top, right, bottom) rectangles, `None` for
    /// everything. Clears the damage.
    pub fn take_window(&mut self, scroll: (f32, f32), scale: f32, origin: (i32, i32)) -> Option<Vec<DevRect>> {
        let same = self.shown == Some((scroll, scale));
        self.shown = Some((scroll, scale));
        let full = std::mem::replace(&mut self.full, false);
        let rects = std::mem::take(&mut self.rects);
        if full || !same {
            return None;
        }
        // Page device px to window px: the window shows the page shifted by
        // the (rounded) scroll.
        let (sx, sy) = ((scroll.0 * scale).round() as i32, (scroll.1 * scale).round() as i32);
        Some(rects.into_iter().map(|(l, t, r, b)| (l - sx + origin.0, t - sy + origin.1, r - sx + origin.0, b - sy + origin.1)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::content::tiles::{LayerInfo, TileBuf, TileLayerKind, TileUpdate};
    use rabbithole_engine::gfx::Color;

    fn frame(tree: &Arc<LayerTree>, gens: &[(i32, i32, u64, bool)]) -> TiledFrame {
        TiledFrame::new(tree.clone(), gens.iter().map(|&(c, r, g, unchanged)| TileUpdate {
            key: TileKey { layer: 0, col: c, row: r },
            gen: g,
            data: if unchanged { TileData::Unchanged } else { TileData::Pixels(TileBuf::owned(Arc::new(vec![g as u32; 65536])).unwrap()) },
        }).collect())
    }

    fn tree(scale: f32) -> Arc<LayerTree> {
        Arc::new(LayerTree { layers: vec![LayerInfo { id: 0, kind: TileLayerKind::Base, origin_dev: (0, 0), size_dev: (512, 512), offset_dev: (0, 0), opaque: true, sticky: None, props: None }], scale, background: Color::WHITE })
    }

    #[test]
    fn only_new_generations_are_changes_and_gone_tiles_are_evicted() {
        let t = tree(1.0);
        let mut s = TileStore::new();
        let d = s.apply(&frame(&t, &[(0, 0, 1, false), (1, 0, 2, false), (0, 1, 3, false)]));
        assert_eq!((d.changed.len(), d.unchanged, d.evicted), (3, 0, 0));
        assert!(d.tree_changed);
        let d = s.apply(&frame(&t, &[(0, 0, 1, false), (1, 0, 5, false), (0, 1, 3, true)]));
        assert_eq!(d.changed, vec![TileKey { layer: 0, col: 1, row: 0 }]);
        assert_eq!((d.unchanged, d.bytes, d.tree_changed), (2, 65536 * 4, false));
        let d = s.apply(&frame(&t, &[(0, 0, 1, false), (1, 0, 5, false)]));
        assert_eq!((d.changed.len(), d.evicted), (0, 1));
        assert_eq!(s.len(), 2);
        // Another scale forgets everything.
        let d = s.apply(&frame(&tree(2.0), &[(0, 0, 1, false)]));
        assert_eq!(d.changed.len(), 1);
        assert!(d.tree_changed);
    }

    #[test]
    fn damage_of_dropped_frames_is_merged_and_scroll_is_full() {
        let t = tree(1.0);
        let mut s = TileStore::new();
        let mut dmg = TileDamage::default();
        dmg.add(&s.apply(&frame(&t, &[(0, 0, 1, false), (1, 0, 1, false)])));
        // First show: unknown, then remembered.
        assert_eq!(dmg.take_window((0.0, 0.0), 1.0, (0, 40)), None);
        // Two frames arrive before the next redraw; the window sees both changes.
        dmg.add(&s.apply(&frame(&t, &[(0, 0, 2, false), (1, 0, 1, false)])));
        dmg.add(&s.apply(&frame(&t, &[(0, 0, 2, false), (1, 0, 3, false)])));
        assert_eq!(dmg.take_window((0.0, 0.0), 1.0, (0, 40)), Some(vec![(0, 40, 256, 296), (256, 40, 512, 296)]));
        // Nothing arrived: no damage.
        assert_eq!(dmg.take_window((0.0, 0.0), 1.0, (0, 40)), Some(Vec::new()));
        // Scrolled: everything.
        dmg.add(&s.apply(&frame(&t, &[(0, 0, 4, false), (1, 0, 3, false)])));
        assert_eq!(dmg.take_window((0.0, 10.0), 1.0, (0, 40)), None);
        // Mapped by the rounded scroll.
        dmg.add(&s.apply(&frame(&t, &[(0, 0, 5, false), (1, 0, 3, false)])));
        assert_eq!(dmg.take_window((0.0, 10.0), 1.0, (0, 40)), Some(vec![(0, 30, 256, 286)]));
    }
}
