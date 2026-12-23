//! Vertex processing, homogeneous clipping, and points and lines (filled
//! triangles are in [`triangles`]).
use super::glsl::batch::{Lanes, LANES};
use super::triangles::{Prepared, Triangle};
use super::*;
/// Guard against runaway draws; large scenes are slow in software but must still draw.
const MAX_WORK: usize = 2 * 1024 * 1024 * 1024;
// A terminal grid draws one instance per cell: thousands per call.
const MAX_INSTANCES: u32 = 1 << 20;
const MAX_INSTANCE_VERTICES: usize = 4_194_304;
const MAX_PREPARED_BYTES: usize = 64 * 1024 * 1024;
/// Vertices shaded before their triangles are set up, so that many instances share the memory.
const SHADED_VERTICES: usize = 65_536;
#[derive(Clone)]
struct Vertex {
    position: [f64; 4],
    varyings: Vec<f64>,
    point_size: f64,
}
impl Vertex {
    fn lerp(&self, b: &Self, t: f64) -> Self {
        let mut position = [0.; 4];
        for (i, p) in position.iter_mut().enumerate() {
            *p = self.position[i] + (b.position[i] - self.position[i]) * t;
        }
        Self {
            position,
            point_size: self.point_size,
            varyings: self
                .varyings
                .iter()
                .zip(&b.varyings)
                .map(|(a, b)| a + (b - a) * t)
                .collect(),
        }
    }
}
/// Vertex shader results of a draw's instances.
#[derive(Default)]
struct Shaded {
    position: Vec<[f64; 4]>,
    /// The varyings of the vertices, one after another.
    varyings: Vec<f64>,
    point_size: Vec<f64>,
}
/// Each distinct index once, and for every index its place among them.
fn distinct(indices: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let (lo, hi) = indices.iter().fold((u32::MAX, 0), |(lo, hi), i| (lo.min(*i), hi.max(*i)));
    let range = (hi - lo) as usize + 1;
    if range > indices.len() * 4 + 1024 {
        return (indices.to_vec(), (0..indices.len() as u32).collect());
    }
    let mut slot = vec![u32::MAX; range];
    let mut unique = Vec::new();
    let order = indices.iter().map(|i| {
        let s = &mut slot[(i - lo) as usize];
        if *s == u32::MAX {
            *s = unique.len() as u32;
            unique.push(*i);
        }
        *s
    }).collect();
    (unique, order)
}
fn distance(v: &Vertex, plane: usize) -> f64 {
    let axis = plane / 2;
    v.position[3]
        + if plane % 2 == 0 {
            v.position[axis]
        } else {
            -v.position[axis]
        }
}
/// The part of a triangle inside the view volume. The sides are left to the
/// pixel bounds (`depth_only`) where every vertex is in front of the eye.
fn clip(vertices: [Vertex; 3], depth_only: bool) -> Vec<Vertex> {
    let mut polygon = vertices.to_vec();
    for plane in if depth_only { 4 } else { 0 }..6 {
        if polygon.is_empty() {
            break;
        }
        let mut out = Vec::new();
        let mut a = polygon.last().unwrap();
        let mut da = distance(a, plane);
        for b in &polygon {
            let db = distance(b, plane);
            if (da >= 0.) != (db >= 0.) {
                let t = da / (da - db);
                out.push(a.lerp(b, t));
            }
            if db >= 0. {
                out.push(b.clone());
            }
            a = b;
            da = db;
        }
        polygon = out;
    }
    polygon
}
impl Context {
    pub(super) fn draw(&mut self, mode: u32, indices: &[u32]) -> Result<()> {
        self.draw_instances(mode, indices, 1)
    }
    pub(super) fn draw_instances(
        &mut self,
        mode: u32,
        indices: &[u32],
        instances: u32,
    ) -> Result<()> {
        // Framebuffer completeness is checked first, then the WebGL stencil rule.
        self.with_draw_framebuffer(|ctx| {
            ctx.validate_stencil_faces()?;
            ctx.validate_output_types()?;
            ctx.draw_instances_current(mode, indices, instances)
        })
    }
    /// ES 3.0 §4.2.1: an output must have the base type of the draw buffer it writes.
    fn validate_output_types(&self) -> Result<()> {
        let Some(e) = self.programs.get(&self.current_program).and_then(|p| p.executable.as_ref()) else { return Ok(()) };
        use framebuffer::BufferKind::*;
        use glsl::types::Scalar;
        // WebGL 2 §5.x: an active draw buffer without a matching output is an error
        // unless nothing can be written (rasterizer discard or a fully closed color mask).
        let writes = !self.rasterizer_discard && self.color_mask.iter().any(|m| *m);
        for (kind, output) in self.draw_buffer_kinds().iter().zip(e.output_kinds) {
            if kind.is_some() && output.is_none() && writes && self.webgl2() && self.draw_framebuffer != 0 {
                return Err(Error::InvalidOperation);
            }
            if let (Some(kind), Some(output)) = (kind, output) {
                let ok = matches!((kind, output), (Normalized | Float, Scalar::Float) | (Int, Scalar::Int) | (Uint, Scalar::Uint));
                if !ok {
                    return Err(Error::InvalidOperation);
                }
            }
        }
        Ok(())
    }
    /// WebGL 1.0 §6.11: with a stencil buffer and the stencil test on, front and back
    /// must agree on the reference value (clamped) and on both masks within its bits.
    fn validate_stencil_faces(&self) -> Result<()> {
        if !self.stencil_test {
            return Ok(());
        }
        if !self.draw_has_stencil() {
            return Ok(());
        }
        let [front, back] = self.stencil_ops;
        let reference = |r: u32| (r as i32).clamp(0, 255);
        if reference(front[1]) != reference(back[1]) || front[2] & 0xFF != back[2] & 0xFF || front[6] & 0xFF != back[6] & 0xFF {
            return Err(Error::InvalidOperation);
        }
        Ok(())
    }
    /// Everything a draw checks before it draws, and what transform feedback
    /// may capture (a context with `set_shadow`).
    pub(super) fn check_draw(&self, mode: u32, highest: Option<u32>, instances: u32) -> Result<()> {
        self.check_draw_framebuffer()?;
        self.validate_stencil_faces()?;
        self.validate_output_types()?;
        let executable = self.programs.get(&self.current_program).and_then(|p| p.executable.as_ref()).ok_or(Error::InvalidOperation)?;
        self.validate_arrays_for_instances(highest, instances)?;
        self.validate_samplers(executable)?;
        let feedback = &self.feedbacks[&self.current_feedback];
        if feedback.active && !feedback.paused && !executable.feedback.is_empty() {
            let ok = match feedback.mode {
                gl::POINTS => mode == gl::POINTS,
                gl::LINES => matches!(mode, gl::LINES | gl::LINE_STRIP | gl::LINE_LOOP),
                _ => matches!(mode, gl::TRIANGLES | gl::TRIANGLE_STRIP | gl::TRIANGLE_FAN),
            };
            if !ok {
                return Err(Error::InvalidOperation);
            }
        }
        for b in &executable.blocks {
            for i in 0..b.instances {
                if self.uniform_range_len(b.binding + i).is_none_or(|len| (len as u32) < b.data_size) {
                    return Err(Error::InvalidOperation);
                }
            }
        }
        Ok(())
    }
    fn draw_instances_current(&mut self, mode: u32, indices: &[u32], instances: u32) -> Result<()> {
        let executable = self
            .programs
            .get(&self.current_program)
            .and_then(|p| p.executable.as_ref())
            .ok_or(Error::InvalidOperation)?
            .clone();
        self.validate_arrays_for_instances(indices.iter().copied().max(), instances)?;
        self.validate_samplers(&executable)?;
        let lines = matches!(mode, gl::LINES | gl::LINE_STRIP | gl::LINE_LOOP);
        let minimum = if mode == gl::POINTS { 1 } else if lines { 2 } else { 3 };
        if indices.len() < minimum || instances == 0 {
            return Ok(());
        }
        let mut points: Vec<Vertex> = Vec::new();
        // Transform feedback: per-instance captured vertex outputs.
        let capture = {
            let f = &self.feedbacks[&self.current_feedback];
            f.active && !f.paused && !executable.feedback.is_empty()
        };
        if capture {
            let f = &self.feedbacks[&self.current_feedback];
            let ok = match f.mode {
                gl::POINTS => mode == gl::POINTS,
                gl::LINES => lines,
                _ => matches!(mode, gl::TRIANGLES | gl::TRIANGLE_STRIP | gl::TRIANGLE_FAN),
            };
            if !ok {
                return Err(Error::InvalidOperation);
            }
        }
        let mut captured: Vec<Vec<u32>> = Vec::new();
        let mut segments: Vec<[Vertex; 2]> = Vec::new();
        let mut vmem = executable.vs_mem.clone();
        let mut fmem = executable.fs_mem.clone();
        // Uniform blocks read their bound buffer ranges; a missing or short one is an error.
        for b in &executable.blocks {
            for i in 0..b.instances {
                match self.uniform_range(b.binding + i) {
                    Some(bytes) if bytes.len() as u32 >= b.data_size => {}
                    _ => return Err(Error::InvalidOperation),
                }
            }
        }
        executable.load_blocks(&mut vmem, &mut fmem, &|binding| self.uniform_range(binding));
        let vertex_work = indices
            .len()
            .checked_mul(instances as usize)
            .ok_or(Error::OutOfMemory)?;
        let mut work = vertex_work
            .checked_mul(executable.vertex.program.code.len().max(1))
            .ok_or(Error::OutOfMemory)?;
        if instances > MAX_INSTANCES || vertex_work > MAX_INSTANCE_VERTICES || work > MAX_WORK {
            return Err(Error::OutOfMemory);
        }
        let rect = self.clip_rect(true);
        if rect[0] >= rect[2] || rect[1] >= rect[3] {
            return Ok(());
        }
        // (Captured vertices are written in order, repeats included.)
        let (unique, order) = if capture { (indices.to_vec(), (0..indices.len() as u32).collect()) } else { distinct(indices) };
        let mut prepared = Prepared::default();
        let mut lanes: Vec<Lanes> = vmem.iter().map(|c| Lanes::splat(*c)).collect();
        let mut shaded = Shaded::default();
        let cells: usize = executable.varyings.iter().map(|v| v.cells as usize).sum();
        let together = (SHADED_VERTICES / unique.len()).max(1) as u32;
        let mut first = 0;
        while first < instances {
            let count = together.min(instances - first);
            self.shade_vertices(&executable, &unique, first..first + count, &mut lanes, &mut shaded, capture.then_some(&mut captured))?;
            for instance in 0..count as usize {
                let base = instance * unique.len();
                let at = |i: usize| base + order[i] as usize;
                let varyings = |i: usize| &shaded.varyings[i * cells..(i + 1) * cells];
                let vertex = |i: usize| Vertex { position: shaded.position[i], varyings: varyings(i).to_vec(), point_size: shaded.point_size[i] };
                let n = indices.len();
                if mode == gl::POINTS {
                    points.extend((0..n).map(|i| vertex(at(i))));
                    continue;
                }
                if lines {
                    let pair = |i: usize| match mode {
                        gl::LINES => (2 * i, 2 * i + 1),
                        _ => (i, (i + 1) % n),
                    };
                    let count = match mode {
                        gl::LINES => n / 2,
                        gl::LINE_STRIP => n - 1,
                        _ => n,
                    };
                    segments.extend((0..count).map(pair).map(|(a, b)| [vertex(at(a)), vertex(at(b))]));
                    continue;
                }
                let count = if mode == gl::TRIANGLES { n / 3 } else { n - 2 };
                for i in 0..count {
                    let ix = match mode {
                        gl::TRIANGLES => [i * 3, i * 3 + 1, i * 3 + 2],
                        gl::TRIANGLE_FAN => [0, i + 1, i + 2],
                        _ if i % 2 == 0 => [i, i + 1, i + 2],
                        _ => [i + 1, i, i + 2],
                    }
                    .map(at);
                    let p = ix.map(|i| &shaded.position[i]);
                    if p.iter().any(|p| p.iter().any(|v| !v.is_finite())) {
                        continue;
                    }
                    // Outside of one side of the view volume altogether?
                    if (0..3).any(|axis| p.iter().all(|p| p[axis] < -p[3]) || p.iter().all(|p| p[axis] > p[3])) {
                        continue;
                    }
                    let in_front = p.iter().all(|p| p[3] > 0.);
                    if in_front && p.iter().all(|p| p[2].abs() <= p[3]) {
                        self.prepare_triangle(p, ix.map(varyings), &rect, &executable, &mut work, &mut prepared)?;
                        continue;
                    }
                    let polygon = clip(ix.map(vertex), in_front);
                    for i in 1..polygon.len().saturating_sub(1) {
                        let v = [&polygon[0], &polygon[i], &polygon[i + 1]];
                        if v.iter().all(|v| v.position[3] > 0.) {
                            self.prepare_triangle(v.map(|v| &v.position), v.map(|v| &v.varyings[..]), &rect, &executable, &mut work, &mut prepared)?;
                        }
                    }
                }
            }
            first += count;
        } // Prepare every instance before the first framebuffer write.
          // All array ranges, indices and resource budgets were checked
          // before the first pixel changes. Error draws leave the buffer intact.
        if capture {
            self.write_feedback(&executable, mode, indices.len(), instances, &captured)?;
        }
        if self.rasterizer_discard {
            return Ok(());
        }
        if !prepared.triangles.is_empty() {
            let size = prepared.triangles.len() * std::mem::size_of::<Triangle>() + prepared.varyings.len() * 8;
            self.pending_bytes += size + fmem.len() * 4;
            let fill = self.fill.clone();
            self.pending.push(triangles::Pass { prepared, shading: executable.shading(), memory: std::mem::take(&mut fmem), fill, work });
        }
        if !self.deferred || self.drawing_to_texture || self.pending_bytes > MAX_PREPARED_BYTES || !points.is_empty() || !segments.is_empty() {
            self.flush();
        }
        if fmem.is_empty() {
            return Ok(());
        }
        for p in &points {
            self.rasterize_point(p, &executable, &mut fmem);
        }
        for s in &segments {
            self.rasterize_line(s, &executable, &mut fmem);
        }
        Ok(())
    }
    /// Runs the vertex shader for every one of `indices` in each instance.
    fn shade_vertices(&self, e: &Executable, indices: &[u32], instances: std::ops::Range<u32>, mem: &mut [Lanes], out: &mut Shaded, mut captured: Option<&mut Vec<Vec<u32>>>) -> Result<()> {
        out.position.clear();
        out.varyings.clear();
        out.point_size.clear();
        let tex = TexAccess::new(self, &self.fill);
        let mut vertices = instances.flat_map(|instance| indices.iter().map(move |index| (*index, instance)));
        loop {
            let mut group = [(0, 0); LANES];
            let mut n = 0;
            for (to, v) in group.iter_mut().zip(&mut vertices) {
                *to = v;
                n += 1;
            }
            if n == 0 {
                return Ok(());
            }
            for a in &e.attributes {
                self.write_attributes(a, &group[..n], mem);
            }
            if let Some(at) = e.vertex_id {
                mem[at as usize] = Lanes(group.map(|(index, _)| index));
            }
            if let Some(at) = e.instance_id {
                mem[at as usize] = Lanes(group.map(|(_, instance)| instance));
            }
            let mask = Lanes(std::array::from_fn(|i| if i < n { !0 } else { 0 }));
            if e.vertex.run_lanes(mem, &tex, &mask).aborted {
                return Err(Error::OutOfMemory);
            }
            let float = |cell: u32, i: usize| f32::from_bits(mem[cell as usize].0[i]) as f64;
            for i in 0..n {
                out.position.push(std::array::from_fn(|c| float(e.position + c as u32, i)));
                for v in e.varyings.iter() {
                    for c in v.vs..v.vs + v.cells {
                        out.varyings.push(if v.float { float(c, i) } else { mem[c as usize].0[i] as f64 });
                    }
                }
                out.point_size.push(e.point_size.map_or(1.0, |a| float(a, i)));
                if let Some(captured) = captured.as_mut() {
                    captured.push(e.feedback.iter().flat_map(|v| (v.addr..v.addr + v.cells).map(|c| mem[c as usize].0[i])).collect());
                }
            }
        }
    }
    /// Moves a triangle to window coordinates and adds it unless it is culled or covers nothing.
    fn prepare_triangle(&self, position: [&[f64; 4]; 3], varyings: [&[f64]; 3], rect: &[i64; 4], e: &Executable, work: &mut usize, out: &mut Prepared) -> Result<()> {
        let inverse_w = position.map(|p| 1. / p[3]);
        let mut order = [0, 1, 2];
        let window = |k: usize| {
            let (p, iw) = (position[k], inverse_w[k]);
            [
                self.viewport[0] as f64 + (p[0] * iw + 1.) * 0.5 * self.viewport[2] as f64,
                self.viewport[1] as f64 + (p[1] * iw + 1.) * 0.5 * self.viewport[3] as f64,
                p[2] * iw,
            ]
        };
        let p = [window(0), window(1), window(2)];
        let mut area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1]) - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
        if area == 0. || !area.is_finite() {
            return Ok(());
        }
        // Preserve the projected polygon's original orientation.
        // The swap below only canonicalizes coverage edge tests.
        let front_facing = (area > 0.) == (self.front_face == gl::CCW);
        if self.cull && (self.cull_mode == gl::FRONT_AND_BACK || (self.cull_mode == gl::FRONT) == front_facing) {
            return Ok(());
        }
        if area < 0. {
            order = [0, 2, 1];
            area = -area;
        }
        let low = |axis: usize| p[0][axis].min(p[1][axis]).min(p[2][axis]).floor() as i64;
        let high = |axis: usize| p[0][axis].max(p[1][axis]).max(p[2][axis]).ceil() as i64;
        let bounds = [low(0).max(rect[0]), low(1).max(rect[1]), high(0).min(rect[2]), high(1).min(rect[3])];
        if bounds[2] <= bounds[0] || bounds[3] <= bounds[1] {
            return Ok(());
        }
        let samples = (bounds[2] - bounds[0]) as usize * (bounds[3] - bounds[1]) as usize;
        *work = work.checked_add(samples.saturating_mul(e.fragment.program.code.len() / 4 + varyings[0].len() + 1)).ok_or(Error::OutOfMemory)?;
        let bytes = (out.triangles.len() + 1) * std::mem::size_of::<Triangle>() + (out.varyings.len() + 3 * varyings[0].len()) * std::mem::size_of::<f64>();
        if *work > MAX_WORK || bytes > MAX_PREPARED_BYTES {
            return Err(Error::OutOfMemory);
        }
        out.triangles.try_reserve(1).map_err(|_| Error::OutOfMemory)?;
        out.varyings.try_reserve(3 * varyings[0].len()).map_err(|_| Error::OutOfMemory)?;
        out.triangles.push(Triangle { position: order.map(|k| p[k]), inverse_w: order.map(|k| inverse_w[k]), bounds, area, front_facing, varyings: out.varyings.len() });
        for k in order {
            out.varyings.extend_from_slice(varyings[k]);
        }
        Ok(())
    }
}

/// Keeps the low `bits` of an integer output, sign-extended for signed formats.
fn truncate_int(v: u32, bits: u8, signed: bool) -> u32 {
    if bits == 0 || bits >= 32 {
        return v;
    }
    let mask = (1u32 << bits) - 1;
    let x = v & mask;
    if signed && x & (1 << (bits - 1)) != 0 { x | !mask } else { x }
}

impl Context {
    /// Writes a fragment output to draw buffer `buffer` when its image is integer or
    /// floating point; returns false for RGBA8 images.
    fn store_wide(&mut self, buffer: usize, at: usize, cells: [u32; 4]) -> bool {
        let Some(img) = self.wide_colors.get(buffer).and_then(|w| w.as_ref()) else { return false };
        let new = self.wide_value(&img.fmt, img.texels[at], cells);
        let mask = self.color_mask;
        let img = self.wide_colors[buffer].as_mut().unwrap();
        for c in 0..4 {
            if mask[c] {
                img.texels[at][c] = new[c];
            }
        }
        true
    }
}
impl Fill {
    /// The texel a fragment output gives over `old` in a wide image, before the color mask.
    pub(super) fn wide_value(&self, fmt: &format::Format, old: [u32; 4], cells: [u32; 4]) -> [u32; 4] {
        let fmt = *fmt;
        let mut new = match fmt.kind {
            format::Kind::Int | format::Kind::Uint => {
                let signed = fmt.kind == format::Kind::Int;
                std::array::from_fn(|c| truncate_int(cells[c], fmt.bits[c], signed))
            }
            _ if fmt.srgb => {
                // Blend in linear space against the decoded destination, then encode.
                let old = old.map(f32::from_bits);
                let dest = [framebuffer::srgb_decode(old[0]), framebuffer::srgb_decode(old[1]), framebuffer::srgb_decode(old[2]), old[3]];
                let color = self.blend.apply(cells.map(|c| clamp(f32::from_bits(c))), dest);
                framebuffer::color_texel(color, &fmt)
            }
            _ => {
                let color = self.blend.apply_unclamped(cells.map(f32::from_bits), old.map(f32::from_bits));
                format::from_rgba(color.map(|v| v as f64), &fmt)
            }
        };
        if matches!(fmt.kind, format::Kind::Int | format::Kind::Uint) {
            format::mask_layout(&mut new, fmt.layout, 0, 1);
        }
        new
    }
}
impl Context {
    /// Writes fragment outputs 1–3 to their draw buffers (MRT), blended like output 0.
    fn write_extra_outputs(&mut self, e: &Executable, fmem: &[u32], at: usize) {
        for &(buffer, addr) in &e.extra_outputs {
            let a = addr as usize;
            if self.store_wide(buffer, at, [fmem[a], fmem[a + 1], fmem[a + 2], fmem[a + 3]]) {
                continue;
            }
            let Some(Some(img)) = self.extra_colors.get(buffer - 1) else { continue };
            let source: [f32; 4] = std::array::from_fn(|k| clamp(f32::from_bits(fmem[addr as usize + k])));
            let destination: [f32; 4] = std::array::from_fn(|k| img[at * 4 + k] as f32 / 255.);
            let color = self.blend.apply(source, destination);
            let mask = self.color_mask;
            let Some(Some(img)) = self.extra_colors.get_mut(buffer - 1) else { continue };
            for k in 0..4 {
                if mask[k] {
                    img[at * 4 + k] = byte(color[k]);
                }
            }
        }
    }
    /// Writes captured vertices as independent primitives (GLES 3.0 §2.15.2).
    fn write_feedback(&mut self, e: &Executable, mode: u32, per_instance: usize, instances: u32, captured: &[Vec<u32>]) -> Result<()> {
        // Expand strips, fans and loops into the vertex order of independent primitives.
        let order = |n: usize| -> Vec<usize> {
            match mode {
                gl::POINTS => (0..n).collect(),
                gl::LINES => (0..n / 2 * 2).collect(),
                gl::LINE_STRIP => (0..n.saturating_sub(1)).flat_map(|i| [i, i + 1]).collect(),
                gl::LINE_LOOP => (0..n).flat_map(|i| [i, (i + 1) % n]).collect(),
                gl::TRIANGLES => (0..n / 3 * 3).collect(),
                gl::TRIANGLE_STRIP => (0..n.saturating_sub(2)).flat_map(|i| if i % 2 == 0 { [i, i + 1, i + 2] } else { [i + 1, i, i + 2] }).collect(),
                _ => (0..n.saturating_sub(2)).flat_map(|i| [0, i + 1, i + 2]).collect(),
            }
        };
        let verts_per_prim = match mode {
            gl::POINTS => 1,
            gl::LINES | gl::LINE_STRIP | gl::LINE_LOOP => 2,
            _ => 3,
        };
        let mut sequence: Vec<&Vec<u32>> = Vec::new();
        for i in 0..instances as usize {
            let base = i * per_instance;
            for k in order(per_instance) {
                sequence.push(&captured[base + k]);
            }
        }
        let separate = e.feedback_mode == 0x8C8D;
        let f = self.feedbacks[&self.current_feedback].clone();
        // Check every destination range before writing anything.
        let streams: Vec<(usize, usize, usize)> = if separate {
            e.feedback.iter().enumerate().scan(0usize, |cell, (i, v)| {
                let start = *cell;
                *cell += v.cells as usize;
                Some((i, start, v.cells as usize))
            }).collect()
        } else {
            vec![(0, 0, e.feedback.iter().map(|v| v.cells as usize).sum())]
        };
        for &(binding, _, cells) in &streams {
            let (id, offset, size) = f.buffers[binding];
            let len = self.buffers.get(&id).map_or(0, |b| b.bytes.len());
            let limit = if size == 0 { len.saturating_sub(offset) } else { size.min(len.saturating_sub(offset)) };
            if f.written[binding] + sequence.len() * cells * 4 > limit {
                return Err(Error::InvalidOperation);
            }
        }
        for &(binding, start, cells) in &streams {
            let (id, offset, _) = f.buffers[binding];
            let mut at = offset + f.written[binding];
            let bytes = &mut self.buffers.get_mut(&id).unwrap().bytes;
            for v in &sequence {
                for c in &v[start..start + cells] {
                    bytes[at..at + 4].copy_from_slice(&c.to_le_bytes());
                    at += 4;
                }
            }
            self.feedbacks.get_mut(&self.current_feedback).unwrap().written[binding] += sequence.len() * cells * 4;
        }
        self.feedbacks.get_mut(&self.current_feedback).unwrap().primitives += (sequence.len() / verts_per_prim) as u64;
        Ok(())
    }
    fn depth_passes(&self, stored: f32, at: usize) -> bool {
        self.depth_compare(stored, self.depth[at])
    }
}
impl Fill {
    pub(super) fn depth_compare(&self, stored: f32, old: f32) -> bool {
        match self.depth_func {
            gl::NEVER => false,
            gl::LESS => stored < old,
            gl::EQUAL => stored == old,
            gl::LEQUAL => stored <= old,
            gl::GREATER => stored > old,
            gl::NOTEQUAL => stored != old,
            gl::GEQUAL => stored >= old,
            _ => true,
        }
    }
}
impl Context {
    fn to_window(&self, p: &[f64; 4]) -> Option<[f64; 4]> {
        if p[3] <= 0.0 || !p.iter().all(|v| v.is_finite()) {
            return None;
        }
        let iw = 1.0 / p[3];
        Some([
            self.viewport[0] as f64 + (p[0] * iw + 1.0) * 0.5 * self.viewport[2] as f64,
            self.viewport[1] as f64 + (p[1] * iw + 1.0) * 0.5 * self.viewport[3] as f64,
            (self.depth_range.0 as f64 + (self.depth_range.1 - self.depth_range.0) as f64 * (p[2] * iw * 0.5 + 0.5)).clamp(0.0, 1.0),
            iw,
        ])
    }
    /// Shades one fragment with ready varying cells; applies depth test, blending and masks.
    #[allow(clippy::too_many_arguments)]
    fn shade(&mut self, e: &Executable, fmem: &mut [u32], x: i64, y: i64, depth: f32, iw: f64, cells: &[u32], point_coord: Option<[f32; 2]>) {
        let rect = self.clip_rect(true);
        if x < rect[0] || y < rect[1] || x >= rect[2] || y >= rect[3] {
            return;
        }
        let at = self.pixel_index(x, y);
        let mut stored_depth = self.stored_depth(depth);
        if !self.stencil_apply(at, true, None) {
            return;
        }
        if self.depth_test && e.frag_depth.is_none() && !self.depth_passes(stored_depth, at) {
            self.stencil_apply(at, true, Some(false));
            return;
        }
        let mut offset = 0;
        for var in e.varyings.iter() {
            let n = var.cells as usize;
            fmem[var.fs as usize..var.fs as usize + n].copy_from_slice(&cells[offset..offset + n]);
            offset += n;
        }
        if let Some(a) = e.frag_coord {
            let a = a as usize;
            fmem[a..a + 4].copy_from_slice(&[(x as f32 + 0.5).to_bits(), (y as f32 + 0.5).to_bits(), depth.to_bits(), (iw as f32).to_bits()]);
        }
        if let Some(a) = e.front_facing {
            fmem[a as usize] = 1;
        }
        if let (Some(a), Some(pc)) = (e.point_coord, point_coord) {
            fmem[a as usize] = pc[0].to_bits();
            fmem[a as usize + 1] = pc[1].to_bits();
        }
        if let Some(a) = e.frag_depth {
            fmem[a as usize] = depth.to_bits();
        }
        if e.fragment.run(fmem, &TexAccess::new(self, &self.fill)) != glsl::Outcome::Done {
            return;
        }
        if let Some(a) = e.frag_depth {
            stored_depth = self.stored_depth(f32::from_bits(fmem[a as usize]).clamp(0.0, 1.0));
            if self.depth_test && !self.depth_passes(stored_depth, at) {
                return;
            }
        }
        let Some((color_at, _)) = e.color else { return };
        let c = color_at as usize;
        if !self.store_wide(0, at, [fmem[c], fmem[c + 1], fmem[c + 2], fmem[c + 3]]) {
            let source = std::array::from_fn(|k| clamp(f32::from_bits(fmem[c + k])));
            let destination = std::array::from_fn(|k| self.rgba[at * 4 + k] as f32 / 255.);
            let mut color = self.blend.apply(source, destination);
            if !self.alpha_channel {
                color[3] = 1.;
            }
            for k in 0..4 {
                if self.color_mask[k] {
                    self.rgba[at * 4 + k] = byte(color[k]);
                }
            }
        }
        self.write_extra_outputs(e, fmem, at);
        self.samples_passed += 1;
        self.stencil_apply(at, true, Some(true));
        if self.depth_test && self.depth_mask {
            self.depth[at] = stored_depth;
        }
    }
    fn cells(e: &Executable, varyings: &[f64]) -> Vec<u32> {
        let mut out = Vec::with_capacity(varyings.len());
        let mut offset = 0;
        for var in e.varyings.iter() {
            for j in 0..var.cells as usize {
                let raw = varyings[offset + j];
                out.push(if var.float { (raw as f32).to_bits() } else { raw as u32 });
            }
            offset += var.cells as usize;
        }
        out
    }
    /// Points are squares of gl_PointSize pixels around the vertex (GLES 3.0 §3.4).
    fn rasterize_point(&mut self, v: &Vertex, e: &Executable, fmem: &mut [u32]) {
        let p = &v.position;
        if (0..3).any(|i| p[i] < -p[3] || p[i] > p[3]) {
            return;
        }
        let Some(w) = self.to_window(p) else { return };
        let size = v.point_size.clamp(1.0, 64.0);
        let cells = Self::cells(e, &v.varyings);
        let (x0, x1) = ((w[0] - size / 2.0).round() as i64, (w[0] + size / 2.0).round() as i64);
        let (y0, y1) = ((w[1] - size / 2.0).round() as i64, (w[1] + size / 2.0).round() as i64);
        for y in y0..y1.max(y0 + 1) {
            for x in x0..x1.max(x0 + 1) {
                let s = ((x as f64 + 0.5 - (w[0] - size / 2.0)) / size) as f32;
                let t = (0.5 - (y as f64 + 0.5 - w[1]) / size) as f32;
                self.shade(e, fmem, x, y, w[2] as f32, w[3], &cells, Some([s, t]));
            }
        }
    }
    /// One-pixel-wide lines with perspective-correct varyings (GLES 3.0 §3.5).
    fn rasterize_line(&mut self, seg: &[Vertex; 2], e: &Executable, fmem: &mut [u32]) {
        // Clip against the view volume (Liang–Barsky in homogeneous space).
        let (a, b) = (&seg[0], &seg[1]);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for plane in 0..6 {
            let da = distance(a, plane);
            let db = distance(b, plane);
            if da < 0.0 && db < 0.0 {
                return;
            }
            if da < 0.0 {
                t0 = t0.max(da / (da - db));
            } else if db < 0.0 {
                t1 = t1.min(da / (da - db));
            }
        }
        if t0 > t1 {
            return;
        }
        let (a, b) = (a.lerp(b, t0), a.lerp(b, t1));
        let (Some(wa), Some(wb)) = (self.to_window(&a.position), self.to_window(&b.position)) else { return };
        let (dx, dy) = (wb[0] - wa[0], wb[1] - wa[1]);
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as i64;
        let flat_cells = Self::cells(e, &b.varyings);
        for i in 0..steps {
            let t = (i as f64 + 0.5) / steps as f64;
            let (x, y) = ((wa[0] + dx * t).floor() as i64, (wa[1] + dy * t).floor() as i64);
            let iw = wa[3] + (wb[3] - wa[3]) * t;
            let depth = (wa[2] + (wb[2] - wa[2]) * t) as f32;
            let mut cells = Vec::with_capacity(flat_cells.len());
            let mut offset = 0;
            for var in e.varyings.iter() {
                for j in 0..var.cells as usize {
                    let k = offset + j;
                    cells.push(if var.flat || !var.float {
                        flat_cells[k]
                    } else {
                        let v = (a.varyings[k] * wa[3] * (1.0 - t) + b.varyings[k] * wb[3] * t) / iw;
                        (v as f32).to_bits()
                    });
                }
                offset += var.cells as usize;
            }
            self.shade(e, fmem, x, y, depth, iw, &cells, None);
        }
    }
}

/// Texture access for shader execution.
pub(super) struct TexAccess<'a> {
    ctx: &'a Context,
    fill: &'a Fill,
    /// What each sampled unit resolved to: (unit, kind of sampler, texture).
    units: std::cell::RefCell<Vec<(u32, glsl::types::SamplerDim, texture::Sampled<'a>)>>,
}
impl<'a> TexAccess<'a> {
    pub(super) fn new(ctx: &'a Context, fill: &'a Fill) -> Self {
        TexAccess { ctx, fill, units: Default::default() }
    }
    fn unit(&self, unit: u32, dim: glsl::types::SamplerDim) -> texture::Sampled<'a> {
        let mut units = self.units.borrow_mut();
        if let Some((.., s)) = units.iter().find(|(u, d, _)| *u == unit && *d == dim) {
            return *s;
        }
        let s = self.ctx.sampled(self.fill, unit, dim);
        units.push((unit, dim, s));
        s
    }
}
impl glsl::Textures for TexAccess<'_> {
    fn sample(&self, unit: u32, dim: glsl::types::SamplerDim, coord: [f32; 3], lod: Option<f32>, bias: f32, offset: [i32; 3], compare: Option<f32>, grad: Option<([f32; 3], [f32; 3])>) -> [u32; 4] {
        self.unit(unit, dim).sample(dim, coord, lod, bias, offset, compare, grad)
    }
    fn sample_lanes(&self, l: &glsl::batch::Lookup, mask: &Lanes) -> [Lanes; 4] {
        self.unit(l.unit, l.dim).sample_lanes(l, mask)
    }
    fn fetch(&self, unit: u32, dim: glsl::types::SamplerDim, coord: [i32; 3], lod: i32, offset: [i32; 3]) -> [u32; 4] {
        self.ctx.fetch(self.fill, unit, dim, [coord[0] + offset[0], coord[1] + offset[1], coord[2] + offset[2]], lod)
    }
    fn size(&self, unit: u32, dim: glsl::types::SamplerDim, lod: i32) -> [i32; 3] {
        self.ctx.unit_level_size(self.fill, unit, dim, lod)
    }
}
