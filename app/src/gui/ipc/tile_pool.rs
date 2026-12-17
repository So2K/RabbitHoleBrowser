//! Tiles between a renderer process and the browser (Linux).
//!
//! The browser grants a tab pools of tile slots in shared memory
//! (`BUFFER_TILES`, [`TILE_BYTES`] per slot). The renderer ([`TileSender`])
//! writes only the tiles the browser does not hold into free slots and sends
//! their places with the layer tree; a tile the browser holds at the same
//! generation travels as `Unchanged`. The browser ([`TileMirror`]) keeps what
//! the last tile frame listed, resolves `Unchanged` from it, and builds the
//! frame's tiles as views into the mappings: no pixel is copied on this side.
//! A slot is the renderer's again once every view of it is dropped (the
//! mirror replaced the tile and no frame on screen shows it), when the
//! browser sends `ReleaseTiles`.
//!
//! The renderer is not trusted: slots and buffers are checked against what
//! was granted, a slot in use is never accepted again, generations never go
//! back, and the pixels may change under the browser (a torn tile).

use super::codec::{WireTile, WireTileData};
use super::shm::SharedBuffer;
use crate::gui::content::tiles::{LayerTree, TileBuf, TileData, TileKey, TileUpdate, TiledFrame, TILE_BYTES, TILE_PIXELS};
use crate::gui::content::PixelSource;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

/// Slots in one grant (32 MiB), and most grants a tab holds.
pub(super) const SLOTS_PER_GRANT: usize = 128;
pub(super) const GRANT_BYTES: usize = SLOTS_PER_GRANT * TILE_BYTES;
pub(super) const MAX_GRANTS: usize = 3;

/// Grants this renderer asks for at most (`RH_TILES_MAX_GRANTS`, a test
/// knob: 0 sends canvases only).
pub(super) fn max_grants() -> usize {
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("RH_TILES_MAX_GRANTS").ok().and_then(|v| v.parse::<usize>().ok()).map_or(MAX_GRANTS, |n| n.min(MAX_GRANTS)))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- renderer

struct Grant {
    id: u32,
    buf: SharedBuffer,
    busy: Vec<bool>,
}

/// A tile frame being prepared: what to send and the slots it holds.
pub(super) struct Prepared {
    pub wire: Vec<WireTile>,
    /// (buffer, slot) written for this frame.
    reserved: Vec<(u32, u32)>,
    /// What the browser holds once the frame arrives.
    next: HashMap<TileKey, u64>,
}

/// Why a frame could not be prepared.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Need {
    /// More free slots: ask for another grant.
    Grant,
    /// It will not fit (the tab holds all the grants it may).
    Full,
}

/// The renderer's side: slots and what the browser holds.
#[derive(Default)]
pub(super) struct TileSender {
    grants: Vec<Grant>,
    /// Tiles the last tile frame listed, with their generations.
    sent: HashMap<TileKey, u64>,
}

impl TileSender {
    pub fn add_grant(&mut self, id: u32, buf: SharedBuffer) {
        let n = buf.len() / TILE_BYTES;
        self.grants.push(Grant { id, buf, busy: vec![false; n] });
    }

    pub fn grants(&self) -> usize {
        self.grants.len()
    }

    /// The browser does not hold what the last frames said it did.
    pub fn resync(&mut self) {
        self.sent.clear();
    }

    /// The browser let go of these slots.
    pub fn release(&mut self, buffer: u32, slots: &[u32]) {
        if let Some(g) = self.grants.iter_mut().find(|g| g.id == buffer) {
            for &s in slots {
                if let Some(b) = g.busy.get_mut(s as usize) {
                    *b = false;
                }
            }
        }
    }

    pub fn free_slots(&self) -> usize {
        self.grants.iter().map(|g| g.busy.iter().filter(|b| !**b).count()).sum()
    }

    /// Choose and fill slots for the tiles of `frame` the browser lacks.
    pub fn prepare(&mut self, frame: &TiledFrame) -> Result<Prepared, Need> {
        let mut want = 0usize;
        for u in &frame.updates {
            if matches!(u.data, TileData::Pixels(_)) && self.sent.get(&u.key) != Some(&u.gen) {
                want += 1;
            }
        }
        if want > self.free_slots() {
            return Err(if self.grants.len() < max_grants() && want <= SLOTS_PER_GRANT * max_grants() { Need::Grant } else { Need::Full });
        }
        let mut p = Prepared { wire: Vec::with_capacity(frame.updates.len()), reserved: Vec::new(), next: HashMap::with_capacity(frame.updates.len()) };
        for u in &frame.updates {
            p.next.insert(u.key, u.gen);
            let held = self.sent.get(&u.key) == Some(&u.gen);
            let data = match &u.data {
                _ if held => WireTileData::Unchanged,
                TileData::Unchanged => WireTileData::Unchanged,
                TileData::Solid(c) => WireTileData::Solid(*c),
                TileData::Pixels(px) => {
                    let (buffer, slot) = self.take_slot().expect("counted free slots");
                    let g = self.grants.iter_mut().find(|g| g.id == buffer).expect("grant");
                    let off = slot as usize * TILE_PIXELS;
                    g.buf.as_mut_slice_u32()[off..off + TILE_PIXELS].copy_from_slice(px.as_slice());
                    p.reserved.push((buffer, slot));
                    WireTileData::Slot { buffer, slot }
                }
            };
            p.wire.push(WireTile { key: u.key, gen: u.gen, data });
        }
        Ok(p)
    }

    fn take_slot(&mut self) -> Option<(u32, u32)> {
        for g in &mut self.grants {
            if let Some(i) = g.busy.iter().position(|b| !*b) {
                g.busy[i] = true;
                return Some((g.id, i as u32));
            }
        }
        None
    }

    /// The frame was queued: the browser will hold these.
    pub fn commit(&mut self, p: Prepared) {
        self.sent = p.next;
    }

    /// The frame was not sent: its slots are free again.
    pub fn rollback(&mut self, p: Prepared) {
        for (b, s) in p.reserved {
            self.release(b, &[s]);
        }
    }
}

// ----------------------------------------------------------------- browser

struct HostGrant {
    id: u32,
    buf: Arc<SharedBuffer>,
    busy: Mutex<Vec<bool>>,
}

/// One slot the browser shows: the pixels are a window on the mapping, and
/// dropping the last view gives the slot back to the renderer.
struct SlotLease {
    grant: Arc<HostGrant>,
    slot: u32,
    release: Arc<dyn Fn(u32, u32) + Send + Sync>,
}

impl PixelSource for SlotLease {
    fn pixels(&self) -> &[u32] {
        self.grant.buf.as_slice_u32()
    }
}

impl Drop for SlotLease {
    fn drop(&mut self) {
        if let Some(b) = lock(&self.grant.busy).get_mut(self.slot as usize) {
            *b = false;
        }
        (self.release)(self.grant.id, self.slot);
    }
}

/// What a tile frame broke (the renderer is told nothing: it is killed).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Violation {
    Buffer,
    Slot,
    InUse,
    Generation,
    Frame,
}

#[derive(Clone)]
enum Held {
    Solid(u32),
    Slot(TileBuf),
}

/// The browser's side: the grants of a tab and the tiles of the last frame.
#[derive(Default)]
pub(super) struct TileMirror {
    grants: Vec<Arc<HostGrant>>,
    tiles: HashMap<TileKey, (u64, Held)>,
}

impl TileMirror {
    pub fn grants(&self) -> usize {
        self.grants.len()
    }

    pub fn bytes(&self) -> usize {
        self.grants.iter().map(|g| g.buf.len()).sum()
    }

    pub fn add_grant(&mut self, id: u32, buf: Arc<SharedBuffer>) {
        let n = buf.len() / TILE_BYTES;
        self.grants.push(Arc::new(HostGrant { id, buf, busy: Mutex::new(vec![false; n]) }));
    }

    /// The renderer gave a grant back. Views on it stay valid (they hold the mapping).
    pub fn remove_grant(&mut self, id: u32) {
        self.grants.retain(|g| g.id != id);
    }

    /// Take a tile frame: the frame's tiles with `Unchanged` resolved, and
    /// whether some could not be (the renderer must send everything again).
    pub fn apply(&mut self, tree: Arc<LayerTree>, wire: &[WireTile], release: &Arc<dyn Fn(u32, u32) + Send + Sync>) -> Result<(TiledFrame, bool), Violation> {
        let mut next: HashMap<TileKey, (u64, Held)> = HashMap::with_capacity(wire.len());
        let mut updates = Vec::with_capacity(wire.len());
        let mut unresolved = false;
        let mut used: HashSet<(u32, u32)> = HashSet::new();
        for t in wire {
            let old = self.tiles.get(&t.key);
            let held = match t.data {
                WireTileData::Unchanged => match old {
                    Some((g, h)) if *g == t.gen => Some(h.clone()),
                    _ => {
                        unresolved = true;
                        None
                    }
                },
                WireTileData::Solid(c) => {
                    if old.is_some_and(|(g, _)| *g > t.gen) { return Err(Violation::Generation); }
                    Some(Held::Solid(c))
                }
                WireTileData::Slot { buffer, slot } => {
                    if old.is_some_and(|(g, _)| *g > t.gen) { return Err(Violation::Generation); }
                    let grant = self.grants.iter().find(|g| g.id == buffer).ok_or(Violation::Buffer)?;
                    if slot as usize >= grant.buf.len() / TILE_BYTES { return Err(Violation::Slot); }
                    if !used.insert((buffer, slot)) { return Err(Violation::Slot); }
                    {
                        let mut busy = lock(&grant.busy);
                        if busy[slot as usize] { return Err(Violation::InUse); }
                        busy[slot as usize] = true;
                    }
                    let lease: Arc<dyn PixelSource> = Arc::new(SlotLease { grant: grant.clone(), slot, release: release.clone() });
                    Some(Held::Slot(TileBuf::view(lease, slot as usize * TILE_PIXELS).ok_or(Violation::Slot)?))
                }
            };
            if let Some(h) = held {
                let data = match &h {
                    Held::Solid(c) => TileData::Solid(*c),
                    Held::Slot(b) => TileData::Pixels(b.clone()),
                };
                updates.push(TileUpdate { key: t.key, gen: t.gen, data });
                next.insert(t.key, (t.gen, h));
            }
        }
        self.tiles = next;
        let frame = TiledFrame::new(tree, updates);
        if !frame.valid() {
            return Err(Violation::Frame);
        }
        Ok((frame, unresolved))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::content::tiles::{LayerInfo, TileLayerKind};
    use rabbithole_engine::gfx::Color;

    fn tree(w: u32, h: u32) -> Arc<LayerTree> {
        Arc::new(LayerTree { layers: vec![LayerInfo { id: 0, kind: TileLayerKind::Base, origin_dev: (0, 0), size_dev: (w, h), offset_dev: (0, 0), opaque: true, sticky: None }], scale: 1.0, background: Color::WHITE })
    }

    fn frame(tree: &Arc<LayerTree>, gens: &[(i32, i32, u64, Option<u32>)]) -> TiledFrame {
        TiledFrame::new(tree.clone(), gens.iter().map(|&(c, r, g, fill)| TileUpdate {
            key: TileKey { layer: 0, col: c, row: r },
            gen: g,
            data: match fill {
                Some(v) => TileData::Pixels(TileBuf::owned(Arc::new(vec![v; TILE_PIXELS])).unwrap()),
                None => TileData::Solid(g as u32),
            },
        }).collect())
    }

    /// A pair of mappings of one granted buffer: the renderer's and the browser's.
    fn grant(id: u32, slots: usize) -> (SharedBuffer, Arc<SharedBuffer>) {
        let browser = SharedBuffer::create_for_peer(slots * TILE_BYTES).unwrap();
        let fd = browser.fd().try_clone_to_owned().unwrap();
        let renderer = SharedBuffer::map_readwrite(fd, slots * TILE_BYTES).unwrap();
        let _ = id;
        (renderer, Arc::new(browser))
    }

    fn setup(slots: usize) -> (TileSender, TileMirror, Arc<Mutex<Vec<(u32, u32)>>>, Arc<dyn Fn(u32, u32) + Send + Sync>) {
        let (r, b) = grant(9, slots);
        let mut s = TileSender::default();
        s.add_grant(9, r);
        let mut m = TileMirror::default();
        m.add_grant(9, b);
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        let release: Arc<dyn Fn(u32, u32) + Send + Sync> = Arc::new(move |b, s| l.lock().unwrap().push((b, s)));
        (s, m, log, release)
    }

    #[test]
    fn only_changed_tiles_use_slots_and_slots_come_back_when_views_drop() {
        let (mut s, mut m, log, release) = setup(8);
        let t = tree(512, 256);
        let f1 = frame(&t, &[(0, 0, 1, Some(0xaa)), (1, 0, 2, Some(0xbb))]);
        let p = s.prepare(&f1).unwrap();
        assert_eq!(p.wire.iter().filter(|w| matches!(w.data, WireTileData::Slot { .. })).count(), 2);
        let wire1 = p.wire.clone();
        s.commit(p);
        let (got1, resync) = m.apply(t.clone(), &wire1, &release).unwrap();
        assert!(!resync);
        let px: Vec<u32> = got1.updates.iter().map(|u| match &u.data { TileData::Pixels(b) => b.as_slice()[777], _ => 0 }).collect();
        assert_eq!(px, vec![0xaa, 0xbb]);
        assert_eq!(s.free_slots(), 6);
        // Tile (1,0) changes: one slot; (0,0) is Unchanged and still shown from its slot.
        let f2 = frame(&t, &[(0, 0, 1, Some(0xaa)), (1, 0, 3, Some(0xcc))]);
        let p = s.prepare(&f2).unwrap();
        assert!(matches!(p.wire[0].data, WireTileData::Unchanged));
        assert!(matches!(p.wire[1].data, WireTileData::Slot { .. }));
        let wire2 = p.wire.clone();
        s.commit(p);
        let (got2, resync) = m.apply(t.clone(), &wire2, &release).unwrap();
        assert!(!resync);
        let TileData::Pixels(a) = &got2.updates[0].data else { panic!() };
        let TileData::Pixels(a1) = &got1.updates[0].data else { panic!() };
        assert!(a.same(a1), "the unchanged tile is the same view");
        // The replaced tile's slot is released once the first frame is gone too.
        assert!(log.lock().unwrap().is_empty());
        drop(got1);
        let freed = log.lock().unwrap().clone();
        assert_eq!(freed.len(), 1, "{freed:?}");
        let slots: Vec<u32> = freed.iter().map(|x| x.1).collect();
        s.release(9, &slots);
        assert_eq!(s.free_slots(), 6);
    }

    #[test]
    fn a_frame_that_does_not_fit_asks_for_a_grant_or_is_full() {
        let (mut s, _m, _l, _r) = setup(2);
        let t = tree(768, 256);
        let f = frame(&t, &[(0, 0, 1, Some(1)), (1, 0, 1, Some(2)), (2, 0, 1, Some(3))]);
        assert_eq!(s.prepare(&f).err(), Some(Need::Grant));
        let (r, _) = grant(10, 2);
        s.add_grant(10, r);
        let p = s.prepare(&f).unwrap();
        assert_eq!(s.free_slots(), 1);
        s.rollback(p);
        assert_eq!(s.free_slots(), 4);
        let (r2, _) = grant(11, 2);
        s.add_grant(11, r2);
        let huge = tree(256 * 40, 256 * 40);
        let mut many = Vec::new();
        for r in 0..40 { for c in 0..40 { many.push((c, r, 1, Some(5))); } }
        assert_eq!(s.prepare(&frame(&huge, &many)).err(), Some(Need::Full));
    }

    #[test]
    fn a_hostile_frame_is_refused_and_unchanged_without_a_tile_asks_for_a_resync() {
        let (_s, mut m, _log, release) = setup(4);
        let t = tree(512, 256);
        let key = |c| TileKey { layer: 0, col: c, row: 0 };
        let w = |c, gen, data| WireTile { key: key(c), gen, data };
        // Unknown buffer, slot out of range, a slot named twice.
        assert_eq!(m.apply(t.clone(), &[w(0, 1, WireTileData::Slot { buffer: 3, slot: 0 })], &release).err(), Some(Violation::Buffer));
        assert_eq!(m.apply(t.clone(), &[w(0, 1, WireTileData::Slot { buffer: 9, slot: 4 })], &release).err(), Some(Violation::Slot));
        assert_eq!(m.apply(t.clone(), &[w(0, 1, WireTileData::Slot { buffer: 9, slot: 1 }), w(1, 1, WireTileData::Slot { buffer: 9, slot: 1 })], &release).err(), Some(Violation::Slot));
        // The two failed frames above left no slot busy; this one takes slot 0.
        let (frame1, resync) = m.apply(t.clone(), &[w(0, 5, WireTileData::Slot { buffer: 9, slot: 0 }), w(1, 5, WireTileData::Solid(7))], &release).unwrap();
        assert!(!resync);
        // The same slot again while shown: refused.
        assert_eq!(m.apply(t.clone(), &[w(0, 6, WireTileData::Slot { buffer: 9, slot: 0 })], &release).err(), Some(Violation::InUse));
        // A generation going back.
        assert_eq!(m.apply(t.clone(), &[w(1, 4, WireTileData::Solid(1))], &release).err(), Some(Violation::Generation));
        // Unchanged for a generation the mirror lacks: dropped, resync wanted.
        let (frame2, resync) = m.apply(t.clone(), &[w(0, 5, WireTileData::Unchanged), w(1, 9, WireTileData::Unchanged)], &release).unwrap();
        assert!(resync);
        assert_eq!(frame2.updates.len(), 1);
        drop((frame1, frame2));
    }
}
