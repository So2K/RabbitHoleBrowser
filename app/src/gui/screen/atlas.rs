//! Small pictures (letters, icons, page icons) packed in one texture. What
//! has a place stays there until the texture is full; then all start again.

use std::collections::HashMap;
use std::hash::Hash;

use windows::core::Result;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11ShaderResourceView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Spot {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Rows of pictures of about one height, filled from the left.
#[derive(Default)]
pub struct Shelves {
    side: u32,
    /// Top, height and the used width.
    rows: Vec<(u32, u32, u32)>,
}

impl Shelves {
    pub fn new(side: u32) -> Shelves {
        Shelves { side, rows: Vec::new() }
    }

    pub fn place(&mut self, w: u32, h: u32) -> Option<Spot> {
        if w == 0 || h == 0 {
            return Some(Spot::default());
        }
        let side = self.side;
        // The lowest row that fits and does not waste much.
        let row = self.rows.iter_mut().filter(|r| r.1 >= h && r.1 <= h + h / 3 + 2 && r.2 + w <= side).min_by_key(|r| r.1);
        if let Some(r) = row {
            r.2 += w;
            return Some(Spot { x: r.2 - w, y: r.0, w, h });
        }
        let top = self.rows.last().map_or(0, |r| r.0 + r.1);
        if w > side || top + h > side {
            // No new row fits: any that is high enough will do.
            let r = self.rows.iter_mut().filter(|r| r.1 >= h && r.2 + w <= side).min_by_key(|r| r.1)?;
            r.2 += w;
            return Some(Spot { x: r.2 - w, y: r.0, w, h });
        }
        self.rows.push((top, h, w));
        Some(Spot { x: 0, y: top, w, h })
    }
}

pub struct Atlas<K, V> {
    format: DXGI_FORMAT,
    texture: ID3D11Texture2D,
    pub view: ID3D11ShaderResourceView,
    shelves: Shelves,
    known: HashMap<K, (Spot, V)>,
}

impl<K: Hash + Eq, V: Clone> Atlas<K, V> {
    pub fn new(device: &ID3D11Device, side: u32, format: DXGI_FORMAT) -> Result<Self> {
        let (texture, view) = super::texture(device, (side, side, 1), format, false)?;
        Ok(Atlas { format, texture, view, shelves: Shelves::new(side), known: HashMap::new() })
    }

    pub fn get(&self, key: &K) -> Option<(Spot, V)> {
        self.known.get(key).cloned()
    }

    /// `None`: there is no room left.
    pub fn put<T: Copy>(&mut self, context: &ID3D11DeviceContext, key: K, (w, h): (u32, u32), data: &[T], value: V) -> Option<(Spot, V)> {
        let spot = self.shelves.place(w, h)?;
        super::write(context, &self.texture, 0, (spot.x, spot.y, w, h), data, w as usize);
        self.known.insert(key, (spot, value.clone()));
        Some((spot, value))
    }

    pub fn len(&self) -> usize {
        self.known.len()
    }

    /// Start again in a texture twice as large. False: it is as large as it gets.
    pub fn grow(&mut self, device: &ID3D11Device) -> Result<bool> {
        let side = self.shelves.side * 2;
        if side > 4096 {
            return Ok(false);
        }
        *self = Self::new(device, side, self.format)?;
        Ok(true)
    }

    pub fn clear(&mut self) {
        self.known.clear();
        self.shelves = Shelves::new(self.shelves.side);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_overlaps_and_a_full_shelf_says_so() {
        let mut s = Shelves::new(128);
        let mut seen = [[false; 128]; 128];
        let mut n = 0u32;
        while let Some(r) = s.place(3 + n % 7, 5 + n % 9) {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    assert!(!std::mem::replace(&mut seen[y as usize][x as usize], true), "{r:?} overlaps");
                }
            }
            n += 1;
        }
        assert!(n > 120, "only {n} fit");
        assert_eq!(s.place(0, 9), Some(Spot::default()));
        assert_eq!(s.place(129, 1), None);
    }
}
