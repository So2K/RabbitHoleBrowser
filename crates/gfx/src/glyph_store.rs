//! Glyph bitmaps and colour glyphs shared between the font context of a tab
//! and the raster threads that paint with it. A small number of independently
//! locked shards keeps the locks short and rarely contended.

use std::collections::HashMap;
use std::hash::{BuildHasher, Hash};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::color_glyph::ColorGlyph;
use crate::font::GlyphBitmap;

const SHARDS: usize = 16;

/// A hash map split in [`SHARDS`] independently locked parts.
pub(crate) struct Sharded<K, V> {
    shards: [Mutex<HashMap<K, V>>; SHARDS],
    hasher: std::hash::BuildHasherDefault<crate::fxhash::FxHasher>,
}

impl<K: Hash + Eq, V: Clone> Sharded<K, V> {
    fn new() -> Self {
        Self { shards: std::array::from_fn(|_| Mutex::new(HashMap::new())), hasher: Default::default() }
    }

    fn shard(&self, key: &K) -> MutexGuard<'_, HashMap<K, V>> {
        let h = self.hasher.hash_one(key) as usize;
        // The low bits of a multiplicative hash are weak: use the high ones.
        let i = (h >> (usize::BITS - 4)) % SHARDS;
        self.shards[i].lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn get(&self, key: &K) -> Option<V> {
        self.shard(key).get(key).cloned()
    }

    pub(crate) fn insert(&self, key: K, value: V) {
        self.shard(&key).insert(key, value);
    }

    /// Drop every entry. Values still referenced elsewhere (`Arc`s held by a
    /// running raster job) stay alive until released.
    pub(crate) fn clear(&self) {
        for s in &self.shards {
            let old = std::mem::take(&mut *s.lock().unwrap_or_else(|e| e.into_inner()));
            drop(old);
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.shards.iter().map(|s| s.lock().unwrap_or_else(|e| e.into_inner()).len()).sum()
    }

    /// Fold over every value (reports only).
    pub(crate) fn fold<A>(&self, init: A, mut f: impl FnMut(A, &V) -> A) -> A {
        let mut acc = init;
        for s in &self.shards {
            for v in s.lock().unwrap_or_else(|e| e.into_inner()).values() {
                acc = f(acc, v);
            }
        }
        acc
    }
}

/// (face, glyph, size x4, subpixel quarter | 0x80 when not grid-fitted).
pub(crate) type BitmapKey = (usize, u16, u32, u8);
/// (face, glyph, size x4).
pub(crate) type ColorKey = (usize, u16, u32);

/// What every `FontContext` view of one document family and every
/// `RasterFonts` snapshot of it share.
pub(crate) struct GlyphStore {
    pub bitmaps: Sharded<BitmapKey, Arc<GlyphBitmap>>,
    /// `None`: not a colour glyph.
    pub colors: Sharded<ColorKey, Option<Arc<ColorGlyph>>>,
}

impl GlyphStore {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self { bitmaps: Sharded::new(), colors: Sharded::new() })
    }

    pub(crate) fn clear(&self) {
        self.bitmaps.clear();
        self.colors.clear();
    }
}
