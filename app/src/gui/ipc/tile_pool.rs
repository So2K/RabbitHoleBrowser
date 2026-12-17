//! Tiles between a renderer process and the browser (Linux, Android).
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
//! Android (and any peer whose memory the browser does not show directly)
//! works the other way round: the mirror copies each new tile out of its
//! slot into a private, pooled vector counted in the process's snapshot
//! budget, and gives the slot back at once, in one `ReleaseTiles` per
//! buffer. Only the tiles that changed are copied.
//!
//! The renderer is not trusted: slots and buffers are checked against what
//! was granted, a slot in use is never accepted again, generations never go
//! back, and the pixels may change under the browser (a torn tile).

use super::codec::{WireTile, WireTileData};
use super::shm::SharedBuffer;
use crate::gui::content::tiles::{LayerTree, TileBuf, TileData, TileKey, TileUpdate, TiledFrame, TILE_BYTES, TILE_PIXELS};
use crate::gui::content::PixelSource;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Slots in one grant, and most grants a tab holds: 32 MiB each on Linux;
/// 16 MiB on Android (a grant is one ASharedMemory object, at most 48 MiB,
/// and the process's mapped bytes are limited), up to 192 slots in all.
pub(super) const SLOTS_PER_GRANT: usize = if cfg!(target_os = "android") { 64 } else { 128 };
pub(super) const GRANT_BYTES: usize = SLOTS_PER_GRANT * TILE_BYTES;
pub(super) const MAX_GRANTS: usize = 3;

/// The browser gives slots back: the buffer and the slots of it.
pub(super) type Release = Arc<dyn Fn(u32, &[u32]) + Send + Sync>;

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
    /// Slots shown from the mapping (view mode).
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    busy: Mutex<Vec<bool>>,
}

/// One slot the browser shows: the pixels are a window on the mapping, and
/// dropping the last view gives the slot back to the renderer.
#[cfg(target_os = "linux")]
struct SlotLease {
    grant: Arc<HostGrant>,
    slot: u32,
    release: Release,
}

#[cfg(target_os = "linux")]
impl PixelSource for SlotLease {
    fn pixels(&self) -> &[u32] {
        self.grant.buf.as_slice_u32()
    }
}

#[cfg(target_os = "linux")]
impl Drop for SlotLease {
    fn drop(&mut self) {
        if let Some(b) = lock(&self.grant.busy).get_mut(self.slot as usize) {
            *b = false;
        }
        (self.release)(self.grant.id, &[self.slot]);
    }
}

/// Vectors kept for the next copy (the copies in use are all counted, these are not).
const SPARE_COPIES: usize = 16;

/// Where tile copies are counted and recycled: the bytes held in tiles
/// copied out of the renderer's memory count against a limit shared with
/// the process's other private copies of its pixels.
#[derive(Clone, Default)]
pub(super) struct TileMem {
    used: Arc<AtomicUsize>,
    limit: usize,
    spare: Arc<Mutex<Vec<Vec<u32>>>>,
}

impl TileMem {
    pub fn new(used: Arc<AtomicUsize>, limit: usize) -> TileMem {
        TileMem { used, limit, spare: Default::default() }
    }

    /// Bytes counted now.
    #[cfg(test)]
    pub fn held(&self) -> usize {
        self.used.load(Ordering::Relaxed)
    }

    /// Copy the tile at byte `offset` of `buf`; `None` over the limit.
    fn copy(&self, buf: &SharedBuffer, offset: usize) -> Option<TileBuf> {
        self.used.try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(TILE_BYTES).filter(|sum| *sum <= self.limit)).ok()?;
        // From here the tile's drop gives the charged bytes back.
        let mut tile = PooledTile { px: lock(&self.spare).pop().unwrap_or_default(), mem: self.clone() };
        if tile.px.len() != TILE_PIXELS {
            tile.px.clear();
            tile.px.try_reserve_exact(TILE_PIXELS).ok()?;
            tile.px.resize(TILE_PIXELS, 0);
        }
        if !buf.snapshot_range(offset, &mut tile.px) {
            return None;
        }
        TileBuf::view(Arc::new(tile), 0)
    }
}

/// A tile copied out of a slot; its bytes are counted while it lives.
struct PooledTile {
    px: Vec<u32>,
    mem: TileMem,
}

impl PixelSource for PooledTile {
    fn pixels(&self) -> &[u32] {
        &self.px
    }
}

impl Drop for PooledTile {
    fn drop(&mut self) {
        self.mem.used.fetch_sub(TILE_BYTES, Ordering::Relaxed);
        let px = std::mem::take(&mut self.px);
        if px.len() == TILE_PIXELS {
            let mut spare = lock(&self.mem.spare);
            if spare.len() < SPARE_COPIES {
                spare.push(px);
            }
        }
    }
}

/// How the browser shows what a slot holds.
enum Mode {
    /// Views on the mapping, no copy (all the renderer can do to pixels it
    /// shares is tear them; Linux).
    #[cfg(target_os = "linux")]
    Views,
    /// Private copies of the changed tiles; slots are released at once.
    Copy(TileMem),
}

impl Default for Mode {
    fn default() -> Mode {
        #[cfg(target_os = "linux")]
        return Mode::Views;
        #[cfg(not(target_os = "linux"))]
        Mode::Copy(TileMem::default())
    }
}

/// What a tile frame broke (the renderer is told nothing: it is killed).
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Violation {
    Buffer,
    Slot,
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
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
    /// Tiles the last frame listed that could not be copied (over the
    /// memory limit), with their generations: sent `Unchanged` later, they
    /// stay absent without asking the renderer to send everything again.
    starved: HashMap<TileKey, u64>,
    mode: Mode,
}

impl TileMirror {
    /// A mirror that copies changed tiles out of the slots (and releases
    /// them at once), counting the copies in `mem`.
    pub fn copying(mem: TileMem) -> TileMirror {
        TileMirror { mode: Mode::Copy(mem), ..Default::default() }
    }

    /// Switch to copies counted in `mem` (before any tile frame).
    pub fn copy_into(&mut self, mem: TileMem) {
        self.mode = Mode::Copy(mem);
    }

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
    pub fn apply(&mut self, tree: Arc<LayerTree>, wire: &[WireTile], release: &Release) -> Result<(TiledFrame, bool), Violation> {
        let mut next: HashMap<TileKey, (u64, Held)> = HashMap::with_capacity(wire.len());
        let mut starved: HashMap<TileKey, u64> = HashMap::new();
        let mut updates = Vec::with_capacity(wire.len());
        let mut unresolved = false;
        let mut used: HashSet<(u32, u32)> = HashSet::new();
        // Slots copied out, by buffer: given back once the frame is read.
        let mut freed: Vec<(u32, Vec<u32>)> = Vec::new();
        for t in wire {
            let old = self.tiles.get(&t.key);
            let held = match t.data {
                WireTileData::Unchanged => match old {
                    Some((g, h)) if *g == t.gen => Some(h.clone()),
                    _ if self.starved.get(&t.key) == Some(&t.gen) => {
                        starved.insert(t.key, t.gen);
                        None
                    }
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
                    match &self.mode {
                        #[cfg(target_os = "linux")]
                        Mode::Views => {
                            {
                                let mut busy = lock(&grant.busy);
                                if busy[slot as usize] { return Err(Violation::InUse); }
                                busy[slot as usize] = true;
                            }
                            let lease: Arc<dyn PixelSource> = Arc::new(SlotLease { grant: grant.clone(), slot, release: release.clone() });
                            Some(Held::Slot(TileBuf::view(lease, slot as usize * TILE_PIXELS).ok_or(Violation::Slot)?))
                        }
                        Mode::Copy(mem) => {
                            match freed.iter_mut().find(|f| f.0 == buffer) {
                                Some(f) => f.1.push(slot),
                                None => freed.push((buffer, vec![slot])),
                            }
                            match mem.copy(&grant.buf, slot as usize * TILE_BYTES) {
                                Some(tile) => Some(Held::Slot(tile)),
                                None => {
                                    starved.insert(t.key, t.gen);
                                    None
                                }
                            }
                        }
                    }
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
        self.starved = starved;
        for (buffer, slots) in freed {
            release(buffer, &slots);
        }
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

    fn setup(slots: usize) -> (TileSender, TileMirror, Arc<Mutex<Vec<(u32, u32)>>>, Release) {
        let (r, b) = grant(9, slots);
        let mut s = TileSender::default();
        s.add_grant(9, r);
        let mut m = TileMirror::default();
        m.add_grant(9, b);
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        let release: Release = Arc::new(move |b, s| l.lock().unwrap().extend(s.iter().map(|s| (b, *s))));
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

    /// Like `setup`, with a mirror that copies tiles (counted against `limit_tiles` tiles).
    fn setup_copy(slots: usize, limit_tiles: usize) -> (TileSender, TileMirror, TileMem, Arc<Mutex<Vec<(u32, u32)>>>, Release) {
        let (r, b) = grant(9, slots);
        let mut s = TileSender::default();
        s.add_grant(9, r);
        let mem = TileMem::new(Arc::new(AtomicUsize::new(0)), limit_tiles * TILE_BYTES);
        let mut m = TileMirror::copying(mem.clone());
        m.add_grant(9, b);
        let log = Arc::new(Mutex::new(Vec::new()));
        let l = log.clone();
        let release: Release = Arc::new(move |b, s| l.lock().unwrap().extend(s.iter().map(|s| (b, *s))));
        (s, m, mem, log, release)
    }

    #[test]
    fn copied_tiles_are_private_counted_and_their_slots_are_released_at_once() {
        let (mut s, mut m, mem, log, release) = setup_copy(8, 8);
        let t = tree(512, 256);
        let f1 = frame(&t, &[(0, 0, 1, Some(0xaa)), (1, 0, 2, Some(0xbb))]);
        let p = s.prepare(&f1).unwrap();
        let wire1 = p.wire.clone();
        s.commit(p);
        let (got1, resync) = m.apply(t.clone(), &wire1, &release).unwrap();
        assert!(!resync);
        let px: Vec<u32> = got1.updates.iter().map(|u| match &u.data { TileData::Pixels(b) => b.as_slice()[777], _ => 0 }).collect();
        assert_eq!(px, vec![0xaa, 0xbb]);
        assert_eq!(mem.held(), 2 * TILE_BYTES);
        // Both slots went back when the frame was read, in one call.
        let mut freed = log.lock().unwrap().clone();
        freed.sort();
        assert_eq!(freed, vec![(9, 0), (9, 1)]);
        let slots: Vec<u32> = freed.iter().map(|x| x.1).collect();
        s.release(9, &slots);
        assert_eq!(s.free_slots(), 8);
        // The renderer reuses a slot: the copy the browser holds does not change.
        let f2 = frame(&t, &[(0, 0, 1, Some(0xaa)), (1, 0, 3, Some(0xcc))]);
        let p = s.prepare(&f2).unwrap();
        assert!(matches!(p.wire[0].data, WireTileData::Unchanged));
        let wire2 = p.wire.clone();
        s.commit(p);
        let (got2, _) = m.apply(t.clone(), &wire2, &release).unwrap();
        let TileData::Pixels(a) = &got2.updates[0].data else { panic!() };
        let TileData::Pixels(a1) = &got1.updates[0].data else { panic!() };
        assert!(a.same(a1), "the unchanged tile is the same copy");
        assert_eq!(mem.held(), 3 * TILE_BYTES, "two held by the first frame, one new");
        let TileData::Pixels(b2) = &got2.updates[1].data else { panic!() };
        assert_eq!(b2.as_slice()[0], 0xcc);
        let TileData::Pixels(b1) = &got1.updates[1].data else { panic!() };
        assert_eq!(b1.as_slice()[0], 0xbb, "the old frame still shows the old pixels");
        drop((got1, got2));
        assert_eq!(mem.held(), 2 * TILE_BYTES, "the mirror still holds the last frame's tiles");
        drop(m);
        assert_eq!(mem.held(), 0);
    }

    #[test]
    fn copies_over_the_limit_are_left_out_without_asking_for_everything_again() {
        let (mut s, mut m, mem, log, release) = setup_copy(8, 1);
        let t = tree(512, 256);
        let f1 = frame(&t, &[(0, 0, 1, Some(0xaa)), (1, 0, 2, Some(0xbb))]);
        let p = s.prepare(&f1).unwrap();
        let wire1 = p.wire.clone();
        s.commit(p);
        let (got1, resync) = m.apply(t.clone(), &wire1, &release).unwrap();
        assert!(!resync);
        assert_eq!(got1.updates.len(), 1, "one tile fits, the other is left out");
        assert_eq!(mem.held(), TILE_BYTES);
        assert_eq!(log.lock().unwrap().len(), 2, "both slots are released all the same");
        // Next frame: both tiles `Unchanged` (the renderer thinks the browser holds both).
        let f2 = frame(&t, &[(0, 0, 1, Some(0xaa)), (1, 0, 2, Some(0xbb))]);
        let p = s.prepare(&f2).unwrap();
        assert!(p.wire.iter().all(|w| matches!(w.data, WireTileData::Unchanged)));
        let wire2 = p.wire.clone();
        let (got2, resync) = m.apply(t.clone(), &wire2, &release).unwrap();
        assert!(!resync, "a tile left out for memory is not asked for again");
        assert_eq!(got2.updates.len(), 1);
    }

    #[test]
    fn a_hostile_frame_is_refused_in_copy_mode_too() {
        let (_s, mut m, _mem, _log, release) = setup_copy(4, 8);
        let t = tree(512, 256);
        let key = |c| TileKey { layer: 0, col: c, row: 0 };
        let w = |c, gen, data| WireTile { key: key(c), gen, data };
        assert_eq!(m.apply(t.clone(), &[w(0, 1, WireTileData::Slot { buffer: 3, slot: 0 })], &release).err(), Some(Violation::Buffer));
        assert_eq!(m.apply(t.clone(), &[w(0, 1, WireTileData::Slot { buffer: 9, slot: 4 })], &release).err(), Some(Violation::Slot));
        assert_eq!(m.apply(t.clone(), &[w(0, 1, WireTileData::Slot { buffer: 9, slot: 1 }), w(1, 1, WireTileData::Slot { buffer: 9, slot: 1 })], &release).err(), Some(Violation::Slot));
        let (_f, resync) = m.apply(t.clone(), &[w(0, 5, WireTileData::Slot { buffer: 9, slot: 0 })], &release).unwrap();
        assert!(!resync);
        assert_eq!(m.apply(t.clone(), &[w(0, 4, WireTileData::Solid(1))], &release).err(), Some(Violation::Generation));
        // A slot named again is simply copied again: the browser holds no slot.
        assert!(m.apply(t.clone(), &[w(0, 6, WireTileData::Slot { buffer: 9, slot: 0 })], &release).is_ok());
    }

    #[test]
    fn a_range_snapshot_stays_inside_the_mapping() {
        let (mut r, b) = grant(1, 2);
        r.as_mut_slice_u32()[TILE_PIXELS + 5] = 0x1234;
        let mut out = vec![0u32; TILE_PIXELS];
        assert!(b.snapshot_range(TILE_BYTES, &mut out));
        assert_eq!(out[5], 0x1234);
        assert!(!b.snapshot_range(TILE_BYTES + 4, &mut out), "runs past the end");
        assert!(!b.snapshot_range(TILE_BYTES + 2, &mut out[..4]), "not at a word boundary");
        assert!(!b.snapshot_range(usize::MAX - 3, &mut out[..4]), "no overflow");
        assert!(b.snapshot_range(2 * TILE_BYTES, &mut out[..0]), "nothing to copy at the end");
    }
}
