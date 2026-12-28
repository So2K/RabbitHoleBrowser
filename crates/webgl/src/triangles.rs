//! Triangle rasterization: 2×8 pixels (four quads) at a time.
use super::glsl::batch::{Floats, Lanes, LANES};
use super::raster::TexAccess;
use super::program::Shading;
use super::*;

/// Pixels of one row of a block.
const ROW: usize = LANES / 2;
type Doubles = [f64; LANES];

/// A triangle ready to be filled, counter-clockwise in window coordinates.
#[derive(Debug)]
pub(super) struct Triangle {
    pub position: [[f64; 3]; 3],
    pub inverse_w: [f64; 3],
    pub bounds: [i64; 4],
    pub area: f64,
    pub front_facing: bool,
    /// Where its varyings start in [`Prepared::varyings`]: those of the three vertices in turn.
    pub varyings: usize,
}

/// The triangles of a draw.
#[derive(Debug, Default)]
pub(super) struct Prepared {
    pub triangles: Vec<Triangle>,
    pub varyings: Vec<f64>,
}

/// A draw that is ready to be filled.
#[derive(Debug)]
pub(super) struct Pass {
    pub prepared: Prepared,
    pub shading: Shading,
    /// The fragment shader's memory before it runs.
    pub memory: Vec<u32>,
    pub fill: Fill,
    /// Estimated cost, see [`PARALLEL_WORK`].
    pub work: usize,
}

/// Rows per band of a parallel triangle pass; fixed, so results do not depend
/// on the number of threads.
const BAND_ROWS: usize = 32;
/// Estimated shading work (samples × fragment code size) above which a draw
/// runs on several threads.
const PARALLEL_WORK: usize = 4 * 1024 * 1024;
const MAX_THREADS: usize = 8;

/// The framebuffer images of one band of rows during a triangle pass.
struct Band<'a> {
    /// Pixel index of the band's first texel.
    first: usize,
    /// Window rows covered, [lo, hi).
    rows: (i64, i64),
    rgba: &'a mut [u8],
    depth: &'a mut [f32],
    stencil: &'a mut [u8],
    wide: [Option<(format::Format, &'a mut [[u32; 4]])>; framebuffer::MAX_COLOR_ATTACHMENTS],
    extra: [Option<&'a mut [u8]>; 3],
    samples: u64,
}
impl Band<'_> {
    fn stencil_apply(&mut self, ctx: &Fill, at: usize, front: bool, depth: Option<bool>) -> bool {
        if !ctx.stencil_test || at >= self.stencil.len() {
            return true;
        }
        let (pass, new) = ctx.stencil_step(self.stencil[at], front, depth);
        if let Some(new) = new {
            self.stencil[at] = new;
        }
        pass
    }
    fn depth_passes(&self, ctx: &Fill, stored: f32, at: usize) -> bool {
        self.depth.get(at).is_none_or(|&old| ctx.depth_compare(stored, old))
    }
    fn store_wide(&mut self, ctx: &Fill, buffer: usize, at: usize, cells: [u32; 4]) {
        let Some(Some((fmt, texels))) = self.wide.get_mut(buffer) else { return };
        let Some(old) = texels.get_mut(at) else { return };
        let new = ctx.wide_value(fmt, *old, cells);
        for c in 0..4 {
            if ctx.color_mask[c] {
                old[c] = new[c];
            }
        }
    }
}

/// Edge function from `a` to `b` as `origin + dx * (y - ay) - dy * (x - ax)`.
#[derive(Clone, Copy)]
struct Edge {
    ax: f64,
    ay: f64,
    dx: f64,
    dy: f64,
    /// Whether pixels exactly on the edge belong to the triangle.
    inclusive: bool,
}
impl Edge {
    fn new(a: &[f64; 3], b: &[f64; 3]) -> Edge {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        Edge { ax: a[0], ay: a[1], dx, dy, inclusive: dy < 0. || (dy == 0. && dx < 0.) }
    }
    /// Narrows `lo..hi` to the pixels of rows `y` and `y + 1` that can be inside.
    #[inline(always)]
    fn narrow(&self, y: i64, lo: &mut i64, hi: &mut i64) {
        let row = self.dx * (y as f64 + 0.5 - self.ay);
        let c = row.max(row + self.dx);
        if self.dy == 0. {
            if c < 0. {
                *hi = *lo;
            }
            return;
        }
        // (A pixel of slack on both sides: the exact test follows.)
        let x = self.ax + c / self.dy - 0.5;
        if self.dy > 0. {
            *hi = (x.min(1e9).ceil() as i64).saturating_add(2).min(*hi);
        } else {
            *lo = (x.max(-1e9).floor() as i64).saturating_sub(1).max(*lo);
        }
    }
}

/// Lanes with a covered pixel in their quad.
#[inline(always)]
fn whole_quads(m: &Lanes) -> Lanes {
    Lanes(std::array::from_fn(|i| {
        let x = i % ROW & !1;
        m.0[x] | m.0[x + 1] | m.0[x + ROW] | m.0[x + ROW + 1]
    }))
}

impl Context {
    /// Are there draws that have not reached the images yet?
    pub fn draws_waiting(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Fills the triangles of the waiting draws, in order. Large ones split
    /// the framebuffer into bands of rows shaded on several threads; each band
    /// still sees every triangle in draw order, so depth, stencil and blending
    /// results match a serial pass.
    pub fn flush(&mut self) {
        let passes = std::mem::take(&mut self.pending);
        self.pending_bytes = 0;
        // (All of them draw to the same images: another framebuffer flushes first.)
        let Some(first) = passes.first() else { return };
        let size = (first.fill.width as usize, first.fill.height as usize);
        debug_assert!(passes.iter().all(|p| (p.fill.width as usize, p.fill.height as usize) == size));
        let to_texture = first.fill.drawing_to_texture;
        let work = passes.iter().fold(0usize, |sum, p| sum.saturating_add(p.work));
        let (w, h) = size;
        let parallel = work >= PARALLEL_WORK && h > BAND_ROWS;
        let rows = if parallel { BAND_ROWS } else { h.max(1) };
        let mut rgba = std::mem::take(&mut self.rgba);
        let mut depth = std::mem::take(&mut self.depth);
        let mut stencil = std::mem::take(&mut self.stencil);
        let mut wide = std::mem::take(&mut self.wide_colors);
        let mut extra = std::mem::take(&mut self.extra_colors);
        // A panic while the images are taken out (WebGL calls catch them and
        // the page keeps running) must still put them back.
        let pass = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            fn split<T>(v: &mut [T], unit: usize) -> Vec<&mut [T]> {
                if v.is_empty() || unit == 0 { Vec::new() } else { v.chunks_mut(unit).collect() }
            }
            let unit = rows * w;
            let mut rgba = split(&mut rgba, unit * 4);
            let mut depth = split(&mut depth, unit);
            let mut stencil = split(&mut stencil, unit);
            let mut wide: Vec<Option<(format::Format, Vec<&mut [[u32; 4]]>)>> = wide.iter_mut().map(|img| img.as_mut().map(|img| (img.fmt, split(&mut img.texels, unit)))).collect();
            let mut extra: Vec<Option<Vec<&mut [u8]>>> = extra.iter_mut().map(|img| img.as_mut().map(|img| split(img, unit * 4))).collect();
            fn take<'a, T>(parts: &mut [&'a mut [T]], b: usize) -> &'a mut [T] {
                parts.get_mut(b).map(std::mem::take).unwrap_or_default()
            }
            let mut bands = Vec::new();
            for b in 0..h.div_ceil(rows) {
                let (r0, r1) = ((b * rows) as i64, ((b + 1) * rows).min(h) as i64);
                let window = if to_texture { (r0, r1) } else { (h as i64 - r1, h as i64 - r0) };
                bands.push(Band {
                    first: b * unit,
                    rows: window,
                    rgba: take(&mut rgba, b),
                    depth: take(&mut depth, b),
                    stencil: take(&mut stencil, b),
                    wide: std::array::from_fn(|i| wide.get_mut(i).and_then(|w| w.as_mut()).map(|(fmt, parts)| (*fmt, take(parts, b)))),
                    extra: std::array::from_fn(|i| extra.get_mut(i).and_then(|w| w.as_mut()).map(|parts| take(parts, b))),
                    samples: 0,
                });
            }
            let ctx: &Context = self;
            let threads = if parallel { std::thread::available_parallelism().map_or(1, |n| n.get()).min(MAX_THREADS).min(bands.len()) } else { 1 };
            if threads <= 1 {
                let mut mem = Vec::new();
                for band in &mut bands {
                    passes.iter().for_each(|p| ctx.fill_band(p, &mut mem, band));
                }
                bands.iter().map(|b| b.samples).sum::<u64>()
            } else {
                let queue = std::sync::Mutex::new(bands.into_iter());
                let total = std::sync::atomic::AtomicU64::new(0);
                let run = || {
                    let mut mem = Vec::new();
                    loop {
                        let next = queue.lock().unwrap().next();
                        let Some(mut band) = next else { break };
                        passes.iter().for_each(|p| ctx.fill_band(p, &mut mem, &mut band));
                        total.fetch_add(band.samples, std::sync::atomic::Ordering::Relaxed);
                    }
                };
                // (The caller only sleeps: a tab's watchdog counts what its own
                // thread computes, and the shading is not the script's work.)
                std::thread::scope(|s| {
                    for _ in 0..threads {
                        s.spawn(run);
                    }
                });
                total.into_inner()
            }
        }));
        self.rgba = rgba;
        self.depth = depth;
        self.stencil = stencil;
        self.wide_colors = wide;
        self.extra_colors = extra;
        match pass {
            Ok(samples) => self.samples_passed += samples,
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    /// The part of a draw inside `band`.
    fn fill_band(&self, pass: &Pass, mem: &mut Vec<Lanes>, band: &mut Band) {
        if !pass.prepared.triangles.iter().any(|t| t.bounds[1] < band.rows.1 && t.bounds[3] > band.rows.0) {
            return;
        }
        mem.clear();
        mem.extend(pass.memory.iter().map(|c| Lanes::splat(*c)));
        let tex = TexAccess::new(self, &pass.fill);
        #[cfg(target_arch = "x86_64")]
        if glsl::batch::avx2() {
            // SAFETY: the processor has AVX2, the one thing the function asks for.
            return unsafe { pass.fill.fill_band_avx2(&pass.prepared, &pass.shading, mem, &tex, band) };
        }
        pass.fill.fill_band_lanes(&pass.prepared, &pass.shading, mem, &tex, band)
    }
}

impl Fill {
    #[cfg(target_arch = "x86_64")]
    #[target_feature(enable = "avx2")]
    fn fill_band_avx2(&self, prepared: &Prepared, e: &Shading, mem: &mut [Lanes], tex: &TexAccess, band: &mut Band) {
        self.fill_band_lanes(prepared, e, mem, tex, band)
    }
    #[inline(always)]
    fn fill_band_lanes(&self, prepared: &Prepared, e: &Shading, mem: &mut [Lanes], tex: &TexAccess, band: &mut Band) {
        let count: usize = e.varyings.iter().map(|v| v.cells as usize).sum();
        // Per varying cell: its value over w at each vertex.
        let mut over_w: Vec<[f64; 3]> = Vec::with_capacity(count);
        for t in &prepared.triangles {
            if t.bounds[1] >= band.rows.1 || t.bounds[3] <= band.rows.0 {
                continue;
            }
            let varyings = &prepared.varyings[t.varyings..t.varyings + count * 3];
            over_w.clear();
            over_w.extend((0..count).map(|c| std::array::from_fn(|k| varyings[k * count + c] * t.inverse_w[k])));
            self.fill_triangle(t, varyings, &over_w, e, mem, tex, band);
        }
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    fn fill_triangle(&self, t: &Triangle, varyings: &[f64], over_w: &[[f64; 3]], e: &Shading, mem: &mut [Lanes], tex: &TexAccess, band: &mut Band) {
        let v = &t.position;
        // Polygon offset: factor × max depth slope + units × the smallest resolvable step.
        let offset = if self.polygon_offset {
            let (factor, units) = self.polygon_offset_values;
            let z = |i: usize| v[i][2] * 0.5;
            let (x1, y1, x2, y2) = (v[1][0] - v[0][0], v[1][1] - v[0][1], v[2][0] - v[0][0], v[2][1] - v[0][1]);
            let det = x1 * y2 - x2 * y1;
            let (dzdx, dzdy) = if det != 0.0 { (((z(1) - z(0)) * y2 - (z(2) - z(0)) * y1) / det, ((z(2) - z(0)) * x1 - (z(1) - z(0)) * x2) / det) } else { (0.0, 0.0) };
            factor as f64 * dzdx.abs().max(dzdy.abs()) + units as f64 / 65536.0
        } else {
            0.0
        };
        let edges = [Edge::new(&v[1], &v[2]), Edge::new(&v[2], &v[0]), Edge::new(&v[0], &v[1])];
        let per_area = 1.0 / t.area;
        // A fragment shader that reads no per-fragment input produces the same result
        // for every fragment: run it once per triangle.
        let uniform_shader = e.varyings.is_empty() && e.frag_coord.is_none() && e.front_facing.is_none() && e.frag_depth.is_none() && e.point_coord.is_none();
        let mut uniform_outcome: Option<Lanes> = None;
        let early = self.stencil_test || self.depth_test;
        let need_depth = early || e.frag_coord.is_some() || e.frag_depth.is_some();
        let (near, far) = (self.depth_range.0 as f64, self.depth_range.1 as f64);
        let (y0, y1) = (t.bounds[1].max(band.rows.0), t.bounds[3].min(band.rows.1));
        let mut y = y0 & !1;
        while y < y1 {
            let (mut lo, mut hi) = (t.bounds[0], t.bounds[2]);
            for edge in &edges {
                edge.narrow(y, &mut lo, &mut hi);
            }
            // Pixel index of x = 0 in each of the two rows, inside the band.
            let row = [0, 1].map(|r| {
                let y = y + r;
                (y >= y0 && y < y1).then(|| self.pixel_index(0, y).wrapping_sub(band.first))
            });
            let inside_rows = row.map(|r| if r.is_some() { !0u32 } else { 0 });
            let (bx0, bx1) = (t.bounds[0], t.bounds[2]);
            let mut x = lo & !1;
            while x < hi {
                let left = x;
                x += ROW as i64;
                let px: Doubles = std::array::from_fn(|i| (left + (i % ROW) as i64) as f64 + 0.5);
                let py = [y as f64 + 0.5, y as f64 + 1.5];
                let mut covered = Lanes(std::array::from_fn(|i| {
                    let x = left + (i % ROW) as i64;
                    if x >= bx0 && x < bx1 { inside_rows[i / ROW] } else { 0 }
                }));
                let mut bary = [[0f64; LANES]; 3];
                for (k, edge) in edges.iter().enumerate() {
                    let rows = py.map(|py| edge.dx * (py - edge.ay));
                    for i in 0..LANES {
                        let a = rows[i / ROW] - edge.dy * (px[i] - edge.ax);
                        let inside = (a > 0.) | ((a == 0.) & edge.inclusive);
                        covered.0[i] &= (inside as u32).wrapping_neg();
                        bary[k][i] = a * per_area;
                    }
                }
                if !covered.any() {
                    continue;
                }
                let at = |i: usize| -> usize { row[i / ROW].unwrap_or(usize::MAX / 2).wrapping_add((left + (i % ROW) as i64) as usize) };
                let mut depth = [0f32; LANES];
                let mut stored = [0f32; LANES];
                if need_depth {
                    for i in 0..LANES {
                        let ndc = (bary[0][i] * v[0][2] + bary[1][i] * v[1][2] + bary[2][i] * v[2][2]) * 0.5 + 0.5;
                        depth[i] = ((near + (far - near) * ndc) + offset).clamp(0., 1.) as f32;
                        stored[i] = self.stored_depth(depth[i]);
                    }
                }
                if early {
                    for i in 0..LANES {
                        if covered.0[i] == 0 {
                            continue;
                        }
                        let p = at(i);
                        if !band.stencil_apply(self, p, t.front_facing, None) {
                            covered.0[i] = 0;
                        } else if self.depth_test && e.frag_depth.is_none() && !band.depth_passes(self, stored[i], p) {
                            band.stencil_apply(self, p, t.front_facing, Some(false));
                            covered.0[i] = 0;
                        }
                    }
                    if !covered.any() {
                        continue;
                    }
                }
                let done = match uniform_outcome {
                    Some(done) => done,
                    None => {
                        let mut w: Doubles = [0.; LANES];
                        let mut inverse_w: Doubles = [0.; LANES];
                        for i in 0..LANES {
                            let iw = bary[0][i] * t.inverse_w[0] + bary[1][i] * t.inverse_w[1] + bary[2][i] * t.inverse_w[2];
                            inverse_w[i] = iw;
                            w[i] = 1.0 / iw;
                            covered.0[i] &= ((iw > 0. && iw < f64::INFINITY) as u32).wrapping_neg();
                        }
                        let mut cell = 0;
                        for var in e.varyings.iter() {
                            for j in 0..var.cells as usize {
                                let to = &mut mem[var.fs as usize + j];
                                if var.flat || !var.float {
                                    let raw = varyings[cell];
                                    *to = Lanes::splat(if var.float { (raw as f32).to_bits() } else { raw as u32 });
                                } else {
                                    let q = over_w[cell];
                                    for i in 0..LANES {
                                        to.0[i] = (((bary[0][i] * q[0] + bary[1][i] * q[1] + bary[2][i] * q[2]) * w[i]) as f32).to_bits();
                                    }
                                }
                                cell += 1;
                            }
                        }
                        if let Some(a) = e.frag_coord {
                            let a = a as usize;
                            mem[a] = Lanes(px.map(|v| (v as f32).to_bits()));
                            mem[a + 1] = Lanes(std::array::from_fn(|i| (py[i / ROW] as f32).to_bits()));
                            mem[a + 2] = Lanes::of(depth);
                            mem[a + 3] = Lanes(inverse_w.map(|v| (v as f32).to_bits()));
                        }
                        if let Some(a) = e.front_facing {
                            mem[a as usize] = Lanes::splat(t.front_facing as u32);
                        }
                        if let Some(a) = e.frag_depth {
                            mem[a as usize] = Lanes::of(depth);
                        }
                        let mask = if uniform_shader { Lanes::ALL } else { whole_quads(&covered) };
                        let run = e.fragment.run_lanes(mem, tex, &mask);
                        if uniform_shader {
                            uniform_outcome = Some(run.done);
                        }
                        run.done
                    }
                };
                let mut out = covered.and(&done);
                if !out.any() {
                    continue;
                }
                if let Some(a) = e.frag_depth {
                    // Shader-written depth: late depth test (GLES 3.0 §4.1.5).
                    let written = mem[a as usize].floats();
                    for i in 0..LANES {
                        if out.0[i] == 0 {
                            continue;
                        }
                        stored[i] = self.stored_depth(written[i].clamp(0.0, 1.0));
                        if self.depth_test && !band.depth_passes(self, stored[i], at(i)) {
                            band.stencil_apply(self, at(i), t.front_facing, Some(false));
                            out.0[i] = 0;
                        }
                    }
                }
                let Some((color_at, _)) = e.color else { continue };
                let cells = |a: usize| -> [Lanes; 4] { [mem[a], mem[a + 1], mem[a + 2], mem[a + 3]] };
                let color = cells(color_at as usize);
                if matches!(band.wide.first(), Some(Some(_))) {
                    for i in (0..LANES).filter(|i| out.0[*i] != 0) {
                        band.store_wide(self, 0, at(i), color.map(|c| c.0[i]));
                    }
                } else {
                    self.blend_block(&color, band.rgba, row, left as usize, &out, !self.alpha_channel);
                }
                for &(buffer, addr) in &e.extra_outputs {
                    let color = cells(addr as usize);
                    if matches!(band.wide.get(buffer), Some(Some(_))) {
                        for i in (0..LANES).filter(|i| out.0[*i] != 0) {
                            band.store_wide(self, buffer, at(i), color.map(|c| c.0[i]));
                        }
                    } else if let Some(Some(img)) = band.extra.get_mut(buffer - 1) {
                        self.blend_block(&color, img, row, left as usize, &out, false);
                    }
                }
                band.samples += out.0.iter().map(|m| (m & 1) as u64).sum::<u64>();
                if early {
                    for i in (0..LANES).filter(|i| out.0[*i] != 0) {
                        band.stencil_apply(self, at(i), t.front_facing, Some(true));
                        if self.depth_test && self.depth_mask {
                            if let Some(d) = band.depth.get_mut(at(i)) {
                                *d = stored[i];
                            }
                        }
                    }
                }
            }
            y += 2;
        }
    }

    /// Blends fragment outputs into the RGBA8 pixels of a block under the color
    /// mask. `rows` gives the pixel index of x = 0 in either row.
    #[inline(always)]
    fn blend_block(&self, color: &[Lanes; 4], image: &mut [u8], rows: [Option<usize>; 2], left: usize, out: &Lanes, opaque: bool) {
        // (Not a number counts as zero.)
        let source: [Floats; 4] = std::array::from_fn(|c| color[c].floats().map(|v| if v > 0. { v.min(1.) } else { 0. }));
        // (Past the right edge a block's pixels would be those of the next row.)
        let whole = left + ROW <= self.width as usize;
        let pixel = |i: usize| rows[i / ROW].map(|r| (r + left + i % ROW) * 4);
        let mut old = Lanes::ZERO;
        for r in 0..2 {
            let Some(at) = pixel(r * ROW) else { continue };
            if let Some(block) = image.get(at..at + ROW * 4).filter(|_| whole) {
                for i in 0..ROW {
                    old.0[r * ROW + i] = u32::from_le_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
                }
            } else {
                for i in 0..ROW {
                    if let Some(p) = image.get(at + i * 4..at + i * 4 + 4) {
                        old.0[r * ROW + i] = u32::from_le_bytes([p[0], p[1], p[2], p[3]]);
                    }
                }
            }
        }
        let mut result = if self.blend.is_enabled() {
            let destination: [Floats; 4] = std::array::from_fn(|c| old.0.map(|p| (p >> (c * 8) & 255) as i32 as f32 / 255.));
            self.blend.apply_lanes(&source, &destination)
        } else {
            source
        };
        if opaque {
            result[3] = [1.; LANES];
        }
        let mut new = Lanes::ZERO;
        let mut written = 0u32;
        for c in 0..4 {
            for i in 0..LANES {
                new.0[i] |= ((result[c][i] * 255. + 0.5) as i32 as u32) << (c * 8);
            }
            if self.color_mask[c] {
                written |= 255 << (c * 8);
            }
        }
        let mask = Lanes(out.0.map(|m| m & written));
        old.put(&new, &mask);
        for r in 0..2 {
            let Some(at) = pixel(r * ROW) else { continue };
            if let Some(block) = image.get_mut(at..at + ROW * 4).filter(|_| whole) {
                for i in 0..ROW {
                    block[i * 4..i * 4 + 4].copy_from_slice(&old.0[r * ROW + i].to_le_bytes());
                }
            } else {
                for i in (0..ROW).filter(|i| out.0[r * ROW + i] != 0) {
                    if let Some(p) = image.get_mut(at + i * 4..at + i * 4 + 4) {
                        p.copy_from_slice(&old.0[r * ROW + i].to_le_bytes());
                    }
                }
            }
        }
    }
}
