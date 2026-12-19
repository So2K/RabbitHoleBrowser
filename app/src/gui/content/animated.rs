//! Showing an animated layer on the CPU: the pixels a compositor draws for a
//! layer rastered once and moved by [`LayerProps`] (`RH_GPU`, see
//! `tiles.rs`). The UI's CPU path draws with it, and the GPU compositor's
//! tests take it as the oracle.
//!
//! A layer is premultiplied ARGB. It is moved by an affine map of page-grid
//! device pixels and faded like a CSS group: the layer is composited over
//! what is below it, and the result is mixed with what was below by the
//! opacity (the way `Canvas::end_layer` does for a group painted in place).
//!
//! Accuracy against painting the element at the animated place and opacity
//! (a raster per frame):
//!
//! * identity, or a translation by whole device pixels, with any opacity:
//!   the layer's pixels are copied, not resampled. The result is the layer's
//!   pixels over the background, and equals the per-frame raster up to the
//!   rounding the tile pipeline already has (a channel is off by at most 1
//!   where a pixel is partly covered; every pixel of an opaque rectangle
//!   is exact);
//! * any other transform (a fractional translation, a rotation, a scale):
//!   the layer is resampled bilinearly (texel centres, premultiplied). The
//!   edges of shapes and of text differ from the exact coverage the
//!   painter computes; see the test `compose_matches_rastering_each_tick`
//!   for the bound it holds.

use super::tiles::LayerProps;
use rabbithole_engine::gfx::Canvas;

/// How close to a whole number a translation counts as one.
const WHOLE: f32 = 1e-3;

/// The whole-pixel translation `props` is, if it is one (the layer is then
/// copied, not resampled).
pub(crate) fn whole_translation(p: &LayerProps) -> Option<(i32, i32)> {
    let [a, b, c, d, e, f] = p.transform;
    let whole = (a - 1.0).abs() < 1e-6 && b.abs() < 1e-6 && c.abs() < 1e-6 && (d - 1.0).abs() < 1e-6 && (e - e.round()).abs() < WHOLE && (f - f.round()).abs() < WHOLE;
    whole.then(|| (e.round() as i32, f.round() as i32))
}

/// The opacity as the 0..=255 step the blend uses.
pub(crate) fn fade_of(p: &LayerProps) -> u32 {
    (p.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32
}

/// Composite `src` (premultiplied ARGB, `size` pixels, its top-left pixel at
/// page-grid point `src_origin`) over `dst` (0x00RRGGBB) moved and faded by
/// `props`. Pixel (`base.0 + x`, `base.1 + y`) of `dst` shows page-grid
/// pixel (`x`, `y`). Only pixels inside `clip` (left, top, right, bottom in
/// `dst` pixels) are written.
pub fn blend_with_props(dst: &mut Canvas, src: &[u32], size: (u32, u32), src_origin: (i32, i32), base: (i32, i32), props: &LayerProps, clip: (i32, i32, i32, i32)) {
    let (sw, sh) = (size.0 as usize, size.1 as usize);
    if sw == 0 || sh == 0 || src.len() < sw * sh || !props.valid() {
        return;
    }
    let op = (props.opacity.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    if op == 0 {
        return;
    }
    let [a, b, c, d, e, f] = props.transform;
    let (cx0, cy0) = (clip.0.max(0), clip.1.max(0));
    let (cx1, cy1) = (clip.2.min(dst.width as i32), clip.3.min(dst.height as i32));
    // Where the layer's window lands, in dst pixels.
    let (ox, oy) = (src_origin.0 as f32, src_origin.1 as f32);
    let corners = [(0.0, 0.0), (sw as f32, 0.0), (0.0, sh as f32), (sw as f32, sh as f32)].map(|(x, y)| {
        let (gx, gy) = (ox + x, oy + y);
        (a * gx + c * gy + e + base.0 as f32, b * gx + d * gy + f + base.1 as f32)
    });
    let min_x = corners.iter().map(|p| p.0).fold(f32::INFINITY, f32::min);
    let max_x = corners.iter().map(|p| p.0).fold(f32::NEG_INFINITY, f32::max);
    let min_y = corners.iter().map(|p| p.1).fold(f32::INFINITY, f32::min);
    let max_y = corners.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max);
    // One pixel of margin for the bilinear footprint.
    let x0 = (min_x.floor() as i64 - 1).max(cx0 as i64) as i32;
    let y0 = (min_y.floor() as i64 - 1).max(cy0 as i64) as i32;
    let x1 = (max_x.ceil() as i64 + 1).min(cx1 as i64) as i32;
    let y1 = (max_y.ceil() as i64 + 1).min(cy1 as i64) as i32;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let dw = dst.width as usize;
    let whole = (a - 1.0).abs() < 1e-6 && b.abs() < 1e-6 && c.abs() < 1e-6 && (d - 1.0).abs() < 1e-6
        && (e - e.round()).abs() < WHOLE && (f - f.round()).abs() < WHOLE;
    if whole {
        // A copy: pixel (x, y) of the layer lands at (x + dx, y + dy).
        let (dx, dy) = (src_origin.0 + base.0 + e.round() as i32, src_origin.1 + base.1 + f.round() as i32);
        for py in y0.max(dy)..y1.min(dy + sh as i32) {
            let row = &src[(py - dy) as usize * sw..(py - dy) as usize * sw + sw];
            for px in x0.max(dx)..x1.min(dx + sw as i32) {
                let s = row[(px - dx) as usize];
                if s >> 24 != 0 {
                    put(&mut dst.data[py as usize * dw + px as usize], s, op);
                }
            }
        }
        return;
    }
    let det = a * d - b * c;
    if det.abs() < 1e-12 {
        return;
    }
    // The inverse of the map, grid -> rest position.
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    let (ie, iff) = (-(ia * e + ic * f), -(ib * e + id * f));
    let texel = |x: i64, y: i64| -> [u32; 4] {
        if x < 0 || y < 0 || x >= sw as i64 || y >= sh as i64 {
            return [0; 4];
        }
        let p = src[y as usize * sw + x as usize];
        [p >> 24, (p >> 16) & 255, (p >> 8) & 255, p & 255]
    };
    for py in y0..y1 {
        for px in x0..x1 {
            // The pixel's centre on the grid, then at rest, then in texel units.
            let (gx, gy) = (px as f32 + 0.5 - base.0 as f32, py as f32 + 0.5 - base.1 as f32);
            let (rx, ry) = (ia * gx + ic * gy + ie - ox - 0.5, ib * gx + id * gy + iff - oy - 0.5);
            let (fx0, fy0) = (rx.floor(), ry.floor());
            let (tx, ty) = (rx - fx0, ry - fy0);
            let (ix, iy) = (fx0 as i64, fy0 as i64);
            if ix < -1 || iy < -1 || ix >= sw as i64 || iy >= sh as i64 {
                continue;
            }
            let t = [texel(ix, iy), texel(ix + 1, iy), texel(ix, iy + 1), texel(ix + 1, iy + 1)];
            let w = [(1.0 - tx) * (1.0 - ty), tx * (1.0 - ty), (1.0 - tx) * ty, tx * ty];
            let mut v = [0u32; 4];
            for k in 0..4 {
                let sum: f32 = (0..4).map(|j| t[j][k] as f32 * w[j]).sum();
                v[k] = (sum + 0.5) as u32;
            }
            if v[0] == 0 {
                continue;
            }
            let s = (v[0].min(255) << 24) | (v[1].min(255) << 16) | (v[2].min(255) << 8) | v[3].min(255);
            put(&mut dst.data[py as usize * dw + px as usize], s, op);
        }
    }
}

/// `src` (premultiplied) over `*dst` at opacity `op` (0..=255): the layer
/// over the background, mixed with the background by `op`, rounded as
/// `Canvas::end_layer` does.
#[inline]
pub(crate) fn put(dst: &mut u32, src: u32, op: u32) {
    let a = src >> 24;
    let bg = *dst;
    let ch = |s: u32| {
        let b = (bg >> s) & 255;
        let drawn = (((src >> s) & 255) + (b * (255 - a) + 127) / 255).min(255);
        if op >= 255 { drawn } else { (drawn * op + b * (255 - op) + 127) / 255 }
    };
    *dst = (ch(16) << 16) | (ch(8) << 8) | ch(0);
}
