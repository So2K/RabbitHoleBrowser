//! The plan executed on the CPU: the oracle of the tests, and the way out
//! when the GPU fails after the UI left the page out of the window canvas.

use super::exec::{execute, Batch, SceneBackend, Target};
use super::scene::{Blend, ScenePlan};
use super::tile_cache::{CacheConfig, TileCache};

/// Premultiplied source-over of one `0x00RRGGBB` pixel, as the rasterizer does it.
pub fn over(dst: &mut u32, src: u32) {
    let a = src >> 24;
    if a == 0 {
        return;
    }
    if a == 255 {
        *dst = src & 0xffffff;
        return;
    }
    let channel = |shift: u32| (((src >> shift) & 255) + (((*dst >> shift) & 255) * (255 - a) + 127) / 255).min(255);
    *dst = (channel(16) << 16) | (channel(8) << 8) | channel(0);
}

pub struct SoftBackend {
    slots: Vec<Vec<u32>>,
    /// What the window texture shows (what the CPU painted).
    window: Vec<u32>,
    pub out: Vec<u32>,
    w: usize,
    h: usize,
    /// Start every frame from this colour (a pixel the plan forgets to draw
    /// stays visible in tests) instead of from the window.
    sentinel: Option<u32>,
    pub uploads: u32,
}

impl SoftBackend {
    pub fn new(window: Vec<u32>, w: usize, h: usize, sentinel: Option<u32>) -> SoftBackend {
        SoftBackend { slots: Vec::new(), out: window.clone(), window, w, h, sentinel, uploads: 0 }
    }
}

impl SceneBackend for SoftBackend {
    fn reserve_slots(&mut self, n: u32) {
        while self.slots.len() < n as usize {
            self.slots.push(vec![0xdead_beef; 256 * 256]);
        }
    }
    fn upload(&mut self, slot: u32, w: u32, h: u32, pixels: &[u32], stride: usize) {
        let s = &mut self.slots[slot as usize];
        for y in 0..h as usize {
            s[y * 256..y * 256 + w as usize].copy_from_slice(&pixels[y * stride..y * stride + w as usize]);
        }
        self.uploads += 1;
    }
    fn begin(&mut self, _target: (u32, u32)) {
        if let Some(c) = self.sentinel {
            self.out.fill(c);
        }
    }
    fn draw(&mut self, b: &Batch) {
        for i in b.instances {
            for dy in 0..i.dest.h {
                for dx in 0..i.dest.w {
                    let (x, y) = ((i.dest.x + dx) as usize, (i.dest.y + dy) as usize);
                    if x >= self.w || y >= self.h {
                        continue;
                    }
                    let px = match b.target {
                        Target::Window => self.window[y * self.w + x],
                        Target::Array if i.slot < 0 => i.color,
                        Target::Array => self.slots[i.slot as usize][(i.src.1 + dy) as usize * 256 + (i.src.0 + dx) as usize],
                    };
                    let d = &mut self.out[y * self.w + x];
                    match b.blend {
                        Blend::Opaque => *d = px & 0xff_ffff,
                        Blend::Over => over(d, px),
                    }
                }
            }
        }
    }
    fn end(&mut self) {}
}

/// `canvas` (`w` x `h`, the chrome painted) with the page of `plan` drawn
/// into it by the CPU.
pub fn compose(plan: &ScenePlan, canvas: &[u32], w: usize, h: usize) -> Option<Vec<u32>> {
    if canvas.len() != w * h {
        return None;
    }
    let cfg = CacheConfig { capacity_slots: plan.needed.pinned() + plan.needed.tiles.len(), prefetch_per_frame: 0 };
    let mut cache = TileCache::new(cfg);
    let mut be = SoftBackend::new(canvas.to_vec(), w, h, None);
    execute(&mut cache, plan, 0, &mut be).ok()?;
    Some(be.out)
}
