//! One WebGL context: runs checked commands on ANGLE's current context.
//!
//! The names in the commands are those the page's process gave out; `Names`
//! maps them to GL's. The canvas' drawing buffer is a framebuffer object.

use crate::gl::{with_text, Gl};
use rabbithole_webgl::gl::*;
use rabbithole_webgl::{pixels, Ask, Command, Init, Unpack};
use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::null;

const RASTERIZER_DISCARD: u32 = 0x8C89;
const SCISSOR_TEST: u32 = 0x0C11;
const DEPTH_TEST: u32 = 0x0B71;
const STENCIL_TEST: u32 = 0x0B90;
const CULL_FACE: u32 = 0x0B44;
const POLYGON_OFFSET_FILL: u32 = 0x8037;
const PIXEL_PACK_BUFFER: u32 = 0x88EB;
const PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
const COPY_READ_BUFFER: u32 = 0x8F36;
const COPY_WRITE_BUFFER: u32 = 0x8F37;
const STATIC_DRAW: u32 = 0x88E4;
const MAP_READ_BIT: u32 = 1;
const UNPACK_ALIGN: u32 = 0x0CF5;
const PACK_REVERSE_ROW_ORDER: u32 = 0x93A4;
const ANY_SAMPLES_PASSED: u32 = 0x8C2F;
const PRIMITIVES_WRITTEN: u32 = 0x8C88;
const QUERY_RESULT: u32 = 0x8866;
const TRANSFORM_FEEDBACK: u32 = 0x8E22;
const COMPILE_STATUS: u32 = 0x8B81;
const LINK_STATUS: u32 = 0x8B82;
const DEPTH24_STENCIL8_FORMAT: u32 = 0x88F0;
const DEPTH_STENCIL_UNSIZED: u32 = 0x84F9;
const RGBA8_FORMAT: u32 = 0x8058;
const RGB8_FORMAT: u32 = 0x8051;
const LOWEST_LOD: u32 = 0x813A;
const HIGHEST_LOD: u32 = 0x813B;
/// Largest answer.
const MAX_ANSWER: u64 = 256 << 20;

/// GL names of one kind of object. An unknown name is GL's "no object".
#[derive(Default)]
struct Names(HashMap<u32, u32>);

impl Names {
    fn get(&self, id: u32) -> u32 {
        self.0.get(&id).copied().unwrap_or(0)
    }
    fn make(&mut self, id: u32, gen: unsafe extern "system" fn(i32, *mut u32)) {
        let mut name = 0;
        // SAFETY: room for the one name.
        unsafe { gen(1, &mut name) };
        self.0.insert(id, name);
    }
    fn take(&mut self, id: u32, delete: unsafe extern "system" fn(i32, *const u32)) -> Option<u32> {
        let name = self.0.remove(&id)?;
        // SAFETY: one name.
        unsafe { delete(1, &name) };
        Some(name)
    }
}

/// State that the drawing buffer's own clearing has to put back.
struct Kept {
    scissor: bool,
    discard: bool,
    color_mask: [bool; 4],
    depth_mask: bool,
    stencil_masks: [u32; 2],
    clear_color: [f32; 4],
    clear_depth: f32,
    clear_stencil: i32,
}

/// A counter made of queries that are always running.
#[derive(Default)]
struct Counter {
    query: u32,
    total: u64,
}

pub struct Drawing {
    pub context: *mut c_void,
    init: Init,
    shaders: Names,
    programs: Names,
    buffers: Names,
    textures: Names,
    framebuffers: Names,
    renderbuffers: Names,
    arrays: Names,
    samplers: Names,
    feedbacks: Names,
    /// Uniform locations by program and by the page's location.
    locations: HashMap<u32, HashMap<i32, i32>>,
    program: u32,
    /// The drawing buffer.
    canvas: u32,
    color: u32,
    depth: u32,
    draw: u32,
    read: u32,
    renderbuffer: u32,
    /// Draw and read buffer of the canvas (a page may choose NONE).
    canvas_draw: u32,
    canvas_read: u32,
    kept: Kept,
    /// Buffers bound for pixels (pack, unpack): they are never bound there in
    /// GL, where uploads and answers would go through them.
    pixel_buffers: [u32; 2],
    copy_read: u32,
    copy_write: u32,
    samples: Counter,
    primitives: Counter,
}

fn three(target: u32) -> bool {
    matches!(target, TEXTURE_3D | TEXTURE_2D_ARRAY)
}

fn report(what: &str, text: &[u8], n: i32) {
    eprintln!("rabbithole: the graphics card refused {what}: {}", String::from_utf8_lossy(&text[..(n.max(0) as usize).min(text.len())]).trim());
}

// SAFETY, for every block below: the context is current (`Drawer::context`),
// pointers are to live memory of the length the call reads or writes, and
// ANGLE checks every other argument.
impl Drawing {
    pub fn new(gl: &Gl, context: *mut c_void, init: Init) -> Option<Drawing> {
        let mut new = Drawing {
            context,
            init,
            shaders: Names::default(),
            programs: Names::default(),
            buffers: Names::default(),
            textures: Names::default(),
            framebuffers: Names::default(),
            renderbuffers: Names::default(),
            arrays: Names::default(),
            samplers: Names::default(),
            feedbacks: Names::default(),
            locations: HashMap::new(),
            program: 0,
            canvas: 0,
            color: 0,
            depth: 0,
            draw: 0,
            read: 0,
            renderbuffer: 0,
            canvas_draw: COLOR_ATTACHMENT0,
            canvas_read: COLOR_ATTACHMENT0,
            kept: Kept {
                scissor: false,
                discard: false,
                color_mask: [true; 4],
                depth_mask: true,
                stencil_masks: [u32::MAX; 2],
                clear_color: [0.; 4],
                clear_depth: 1.,
                clear_stencil: 0,
            },
            pixel_buffers: [0; 2],
            copy_read: 0,
            copy_write: 0,
            samples: Counter::default(),
            primitives: Counter::default(),
        };
        unsafe {
            (gl.GenFramebuffers)(1, &mut new.canvas);
            (gl.GenRenderbuffers)(1, &mut new.color);
            if init.depth || init.stencil {
                (gl.GenRenderbuffers)(1, &mut new.depth);
            }
            (gl.PixelStorei)(UNPACK_ALIGN, 1);
        }
        (new.draw, new.read) = (new.canvas, new.canvas);
        new.resize(gl, init.width, init.height)?;
        unsafe {
            (gl.Viewport)(0, 0, init.width as i32, init.height as i32);
            (gl.Scissor)(0, 0, init.width as i32, init.height as i32);
        }
        Some(new)
    }

    fn webgl2(&self) -> bool {
        self.init.version == 2
    }

    pub fn resize(&mut self, gl: &Gl, width: u32, height: u32) -> Option<()> {
        (self.init.width, self.init.height) = (width, height);
        let (w, h) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        unsafe {
            (gl.BindFramebuffer)(FRAMEBUFFER, self.canvas);
            (gl.BindRenderbuffer)(RENDERBUFFER, self.color);
            (gl.RenderbufferStorage)(RENDERBUFFER, if self.init.alpha { RGBA8_FORMAT } else { RGB8_FORMAT }, w, h);
            (gl.FramebufferRenderbuffer)(FRAMEBUFFER, COLOR_ATTACHMENT0, RENDERBUFFER, self.color);
            if self.depth != 0 {
                (gl.BindRenderbuffer)(RENDERBUFFER, self.depth);
                (gl.RenderbufferStorage)(RENDERBUFFER, DEPTH24_STENCIL8_FORMAT, w, h);
                let point = match (self.init.depth, self.init.stencil) {
                    (true, true) => DEPTH_STENCIL_ATTACHMENT,
                    (true, false) => DEPTH_ATTACHMENT,
                    _ => STENCIL_ATTACHMENT,
                };
                (gl.FramebufferRenderbuffer)(FRAMEBUFFER, point, RENDERBUFFER, self.depth);
            }
            (gl.BindRenderbuffer)(RENDERBUFFER, self.renderbuffer);
            let status = (gl.CheckFramebufferStatus)(FRAMEBUFFER);
            self.bind_framebuffers(gl);
            if status != FRAMEBUFFER_COMPLETE {
                eprintln!("rabbithole: no drawing buffer of {width} x {height} on the graphics card ({status:#x}, error {:#x})", (gl.GetError)());
                return None;
            }
        }
        self.discard(gl);
        Some(())
    }

    fn bind_framebuffers(&self, gl: &Gl) {
        unsafe {
            if self.webgl2() {
                (gl.BindFramebuffer)(DRAW_FRAMEBUFFER, self.draw);
                (gl.BindFramebuffer)(READ_FRAMEBUFFER, self.read);
            } else {
                (gl.BindFramebuffer)(FRAMEBUFFER, self.draw);
            }
        }
    }

    /// Clears the drawing buffer, whatever the page's state is.
    pub fn discard(&mut self, gl: &Gl) {
        let k = &self.kept;
        unsafe {
            (gl.BindFramebuffer)(FRAMEBUFFER, self.canvas);
            (gl.Disable)(SCISSOR_TEST);
            (gl.ColorMask)(1, 1, 1, 1);
            (gl.DepthMask)(1);
            (gl.StencilMask)(u32::MAX);
            (gl.ClearColor)(0., 0., 0., 0.);
            (gl.ClearDepthf)(1.);
            (gl.ClearStencil)(0);
            if self.webgl2() {
                (gl.Disable)(RASTERIZER_DISCARD);
                (gl.DrawBuffers)(1, &COLOR_ATTACHMENT0);
            }
            (gl.Clear)(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT | STENCIL_BUFFER_BIT);
            if self.webgl2() {
                (gl.DrawBuffers)(1, &self.canvas_draw);
                self.enable(gl, RASTERIZER_DISCARD, k.discard);
            }
            self.enable(gl, SCISSOR_TEST, k.scissor);
            let [r, g, b, a] = k.color_mask.map(u8::from);
            (gl.ColorMask)(r, g, b, a);
            (gl.DepthMask)(u8::from(k.depth_mask));
            (gl.StencilMaskSeparate)(FRONT, k.stencil_masks[0]);
            (gl.StencilMaskSeparate)(BACK, k.stencil_masks[1]);
            let [r, g, b, a] = k.clear_color;
            (gl.ClearColor)(r, g, b, a);
            (gl.ClearDepthf)(k.clear_depth);
            (gl.ClearStencil)(k.clear_stencil);
        }
        self.bind_framebuffers(gl);
    }

    pub fn uniforms(&mut self, gl: &Gl, program: u32, all: Vec<(String, i32, u32)>) {
        let name = self.programs.get(program);
        let mut map = HashMap::new();
        for (text, location, len) in all {
            let stem = text.strip_suffix("[0]").unwrap_or(&text);
            for i in 0..len.min(4096) {
                let element = if i == 0 { text.clone() } else { format!("{stem}[{i}]") };
                if let Some(found) = with_text(&element, |t| unsafe { (gl.GetUniformLocation)(name, t) }) {
                    map.insert(location.wrapping_add(i as i32), found);
                }
            }
        }
        self.locations.insert(program, map);
    }

    pub fn block_binding(&mut self, gl: &Gl, program: u32, block: &str, binding: u32) {
        let program = self.programs.get(program);
        unsafe {
            if let Some(index) = with_text(block, |t| (gl.GetUniformBlockIndex)(program, t)) {
                (gl.UniformBlockBinding)(program, index, binding);
            }
        }
    }

    fn location(&self, location: i32) -> i32 {
        self.locations.get(&self.program).and_then(|all| all.get(&location)).copied().unwrap_or(-1)
    }

    /// The buffer of a target that is not bound in GL.
    fn pixel_buffer(&self, target: u32) -> Option<u32> {
        match target {
            PIXEL_PACK_BUFFER => Some(self.pixel_buffers[0]),
            PIXEL_UNPACK_BUFFER => Some(self.pixel_buffers[1]),
            _ => None,
        }
    }

    /// Calls `with` with a target at which GL has the buffer of `target`.
    fn on_buffer(&self, gl: &Gl, target: u32, with: impl FnOnce(u32)) {
        let Some(name) = self.pixel_buffer(target) else { return with(target) };
        unsafe {
            (gl.BindBuffer)(COPY_WRITE_BUFFER, name);
            with(COPY_WRITE_BUFFER);
            (gl.BindBuffer)(COPY_WRITE_BUFFER, self.copy_write);
        }
    }

    pub fn answer(&mut self, gl: &Gl, ask: Ask) -> Option<Vec<u8>> {
        match ask {
            Ask::Frame => {
                let (w, h) = (self.init.width, self.init.height);
                let mut out = vec![0; w as usize * h as usize * 4];
                unsafe {
                    (gl.BindFramebuffer)(if self.webgl2() { READ_FRAMEBUFFER } else { FRAMEBUFFER }, self.canvas);
                    if self.webgl2() {
                        (gl.ReadBuffer)(COLOR_ATTACHMENT0);
                    }
                    (gl.PixelStorei)(PACK_REVERSE_ROW_ORDER, 1);
                    (gl.ReadPixels)(0, 0, w as i32, h as i32, RGBA, UNSIGNED_BYTE, out.as_mut_ptr().cast());
                    (gl.PixelStorei)(PACK_REVERSE_ROW_ORDER, 0);
                    if self.webgl2() {
                        (gl.ReadBuffer)(self.canvas_read);
                    }
                }
                self.bind_framebuffers(gl);
                Some(out)
            }
            Ask::Pixels(x, y, w, h, kind) => {
                let (format, ty, size) = match kind {
                    0 => (RGBA, UNSIGNED_BYTE, 4),
                    1 => (RGBA, FLOAT, 16),
                    2 => (RGBA_INTEGER, INT, 16),
                    _ => (RGBA_INTEGER, UNSIGNED_INT, 16),
                };
                let n = u64::from(w).checked_mul(u64::from(h))?.checked_mul(size)?;
                if n > MAX_ANSWER {
                    return None;
                }
                let mut out = vec![0; n as usize];
                unsafe { (gl.ReadPixels)(x, y, w as i32, h as i32, format, ty, out.as_mut_ptr().cast()) };
                Some(out)
            }
            Ask::Buffer(target, offset, len) => {
                if len > MAX_ANSWER {
                    return None;
                }
                let mut out = vec![0u8; len as usize];
                self.on_buffer(gl, target, |target| unsafe {
                    let from = (gl.MapBufferRange)(target, offset as isize, len as isize, MAP_READ_BIT);
                    if !from.is_null() {
                        std::ptr::copy_nonoverlapping(from.cast::<u8>(), out.as_mut_ptr(), out.len());
                        (gl.UnmapBuffer)(target);
                    }
                });
                Some(out)
            }
            Ask::Samples => Some(count(gl, &mut self.samples, ANY_SAMPLES_PASSED)),
            Ask::Primitives => Some(count(gl, &mut self.primitives, PRIMITIVES_WRITTEN)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn image(&self, gl: &Gl, target: u32, level: i32, internal: u32, size: [i32; 3], format: u32, ty: u32, data: Option<&[u8]>) {
        let [w, h, d] = size;
        if data.is_some_and(|data| !holds(data, size, format, ty)) {
            return;
        }
        let data = data.map_or(null(), |d| d.as_ptr().cast());
        unsafe {
            if three(target) {
                (gl.TexImage3D)(target, level, internal as i32, w, h, d, 0, format, ty, data);
            } else {
                (gl.TexImage2D)(target, level, internal as i32, w, h, 0, format, ty, data);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn part(&self, gl: &Gl, target: u32, level: i32, at: [i32; 3], size: [i32; 3], format: u32, ty: u32, data: &[u8]) {
        let ([x, y, z], [w, h, d]) = (at, size);
        if !holds(data, size, format, ty) {
            return;
        }
        unsafe {
            if three(target) {
                (gl.TexSubImage3D)(target, level, x, y, z, w, h, d, format, ty, data.as_ptr().cast());
            } else {
                (gl.TexSubImage2D)(target, level, x, y, w, h, format, ty, data.as_ptr().cast());
            }
        }
    }

    fn enable(&self, gl: &Gl, what: u32, on: bool) {
        unsafe { (if on { gl.Enable } else { gl.Disable })(what) };
    }

    /// Runs `command`; `made` is the name the page's process returned for it.
    pub fn run(&mut self, gl: &Gl, command: Command, made: u32) {
        let v2 = self.webgl2();
        unsafe {
            match command {
                Command::CreateShader(kind) => {
                    self.shaders.0.insert(made, (gl.CreateShader)(kind));
                }
                Command::ShaderSource(id, source) => {
                    let (text, len) = (source.as_ptr().cast(), source.len() as i32);
                    (gl.ShaderSource)(self.shaders.get(id), 1, &text, &len);
                }
                Command::CompileShader(id) => {
                    let id = self.shaders.get(id);
                    (gl.CompileShader)(id);
                    let mut ok = 0;
                    (gl.GetShaderiv)(id, COMPILE_STATUS, &mut ok);
                    if ok == 0 {
                        let (mut n, mut text) = (0, [0u8; 1024]);
                        (gl.GetShaderInfoLog)(id, text.len() as i32, &mut n, text.as_mut_ptr().cast());
                        report("a shader", &text, n);
                    }
                }
                // (Programs may still hold it, so the name stays known.)
                Command::DeleteShader(id) => (gl.DeleteShader)(self.shaders.get(id)),
                Command::CreateProgram => {
                    self.programs.0.insert(made, (gl.CreateProgram)());
                }
                Command::AttachShader(p, s) => (gl.AttachShader)(self.programs.get(p), self.shaders.get(s)),
                Command::DetachShader(p, s) => (gl.DetachShader)(self.programs.get(p), self.shaders.get(s)),
                Command::LinkProgram(id) => {
                    let id = self.programs.get(id);
                    (gl.LinkProgram)(id);
                    let mut ok = 0;
                    (gl.GetProgramiv)(id, LINK_STATUS, &mut ok);
                    if ok == 0 {
                        let (mut n, mut text) = (0, [0u8; 1024]);
                        (gl.GetProgramInfoLog)(id, text.len() as i32, &mut n, text.as_mut_ptr().cast());
                        report("a program", &text, n);
                    }
                }
                Command::UseProgram(id) => {
                    self.program = id;
                    (gl.UseProgram)(self.programs.get(id));
                }
                Command::DeleteProgram(id) => (gl.DeleteProgram)(self.programs.get(id)),
                Command::BindAttrib(p, index, name) => {
                    with_text(&name, |t| (gl.BindAttribLocation)(self.programs.get(p), index, t));
                }
                Command::Uniform(location, components @ 1..=4, v) => {
                    let set = [gl.Uniform1fv, gl.Uniform2fv, gl.Uniform3fv, gl.Uniform4fv][components as usize - 1];
                    set(self.location(location), (v.len() / components as usize) as i32, v.as_ptr());
                }
                Command::UniformI(location, v) => (gl.Uniform1iv)(self.location(location), v.len() as i32, v.as_ptr()),
                Command::UniformV(location, components @ 1..=4, kind, v) => {
                    let at = components as usize - 1;
                    let (location, n) = (self.location(location), (v.len() / components as usize) as i32);
                    match kind {
                        FLOAT => {
                            let v: Vec<f32> = v.iter().map(|v| *v as f32).collect();
                            [gl.Uniform1fv, gl.Uniform2fv, gl.Uniform3fv, gl.Uniform4fv][at](location, n, v.as_ptr());
                        }
                        INT => {
                            let v: Vec<i32> = v.iter().map(|v| *v as i32).collect();
                            [gl.Uniform1iv, gl.Uniform2iv, gl.Uniform3iv, gl.Uniform4iv][at](location, n, v.as_ptr());
                        }
                        _ if v2 => {
                            let v: Vec<u32> = v.iter().map(|v| *v as u32).collect();
                            [gl.Uniform1uiv, gl.Uniform2uiv, gl.Uniform3uiv, gl.Uniform4uiv][at](location, n, v.as_ptr());
                        }
                        _ => {}
                    }
                }
                Command::Matrix(location, n, transpose, v) => self.matrix(gl, location, n.min(255) as u8, n.min(255) as u8, transpose, &v),
                Command::MatrixV(location, cols, rows, transpose, v) => self.matrix(gl, location, cols, rows, transpose, &v),
                Command::CreateVertexArray => self.arrays.make(made, if v2 { gl.GenVertexArrays } else { gl.GenVertexArraysOES }),
                Command::BindVertexArray(id) => (if v2 { gl.BindVertexArray } else { gl.BindVertexArrayOES })(self.arrays.get(id)),
                Command::DeleteVertexArray(id) => {
                    self.arrays.take(id, if v2 { gl.DeleteVertexArrays } else { gl.DeleteVertexArraysOES });
                }
                Command::CreateBuffer => self.buffers.make(made, gl.GenBuffers),
                Command::BindBuffer(target, id) => {
                    let name = self.buffers.get(id);
                    match target {
                        PIXEL_PACK_BUFFER => self.pixel_buffers[0] = name,
                        PIXEL_UNPACK_BUFFER => self.pixel_buffers[1] = name,
                        _ => {
                            match target {
                                COPY_READ_BUFFER => self.copy_read = name,
                                COPY_WRITE_BUFFER => self.copy_write = name,
                                _ => {}
                            }
                            (gl.BindBuffer)(target, name);
                        }
                    }
                }
                Command::BufferData(target, data) => {
                    self.on_buffer(gl, target, |target| (gl.BufferData)(target, data.len() as isize, data.as_ptr().cast(), STATIC_DRAW));
                }
                Command::BufferSize(target, size) => {
                    self.on_buffer(gl, target, |target| (gl.BufferData)(target, size as isize, null(), STATIC_DRAW));
                }
                Command::BufferSubData(target, offset, data) => {
                    self.on_buffer(gl, target, |target| (gl.BufferSubData)(target, offset as isize, data.len() as isize, data.as_ptr().cast()));
                }
                Command::DeleteBuffer(id) => {
                    if let Some(name) = self.buffers.take(id, gl.DeleteBuffers) {
                        for bound in self.pixel_buffers.iter_mut().chain([&mut self.copy_read, &mut self.copy_write]) {
                            if *bound == name {
                                *bound = 0;
                            }
                        }
                    }
                }
                Command::BindBufferRange(target, index, id, offset, size) => {
                    let name = self.buffers.get(id);
                    if size == 0. || name == 0 {
                        (gl.BindBufferBase)(target, index, name);
                    } else {
                        (gl.BindBufferRange)(target, index, name, offset as isize, size as isize);
                    }
                }
                Command::CopyBufferSubData(read, write, from, to, size) => {
                    let lent = self.pixel_buffer(read);
                    if let Some(name) = lent {
                        (gl.BindBuffer)(COPY_READ_BUFFER, name);
                    }
                    // (Unless the target is the one that was lent.)
                    let from_target = if lent.is_some() { COPY_READ_BUFFER } else { read };
                    if write != COPY_READ_BUFFER || lent.is_none() {
                        self.on_buffer(gl, write, |write| (gl.CopyBufferSubData)(from_target, write, from as isize, to as isize, size as isize));
                    } else {
                        (gl.BindBuffer)(COPY_WRITE_BUFFER, self.copy_read);
                        (gl.CopyBufferSubData)(COPY_READ_BUFFER, COPY_WRITE_BUFFER, from as isize, to as isize, size as isize);
                        (gl.BindBuffer)(COPY_WRITE_BUFFER, self.copy_write);
                    }
                    if lent.is_some() {
                        (gl.BindBuffer)(COPY_READ_BUFFER, self.copy_read);
                    }
                }
                Command::AttribPointer(index, size, ty, normalize, stride, offset) => {
                    (gl.VertexAttribPointer)(index, size as i32, ty, u8::from(normalize), stride as i32, offset as *const c_void);
                }
                Command::AttribIPointer(index, size, ty, stride, offset) => {
                    (gl.VertexAttribIPointer)(index, size as i32, ty, stride as i32, offset as *const c_void);
                }
                Command::AttribI(index, [x, y, z, w], signed) => {
                    if signed {
                        (gl.VertexAttribI4i)(index, x as i32, y as i32, z as i32, w as i32);
                    } else {
                        (gl.VertexAttribI4ui)(index, x, y, z, w);
                    }
                }
                Command::EnableAttrib(index, on) => (if on { gl.EnableVertexAttribArray } else { gl.DisableVertexAttribArray })(index),
                Command::Attrib(index, v) => (gl.VertexAttrib4fv)(index, v.as_ptr()),
                Command::AttribDivisor(index, divisor) => (if v2 { gl.VertexAttribDivisor } else { gl.VertexAttribDivisorANGLE })(index, divisor),
                Command::Viewport(x, y, w, h) => (gl.Viewport)(x, y, w as i32, h as i32),
                Command::Scissor(x, y, w, h) => (gl.Scissor)(x, y, w as i32, h as i32),
                Command::EnableScissor(on) => {
                    self.kept.scissor = on;
                    self.enable(gl, SCISSOR_TEST, on);
                }
                Command::EnableDepth(on) => self.enable(gl, DEPTH_TEST, on),
                Command::EnableBlend(on) => self.enable(gl, BLEND, on),
                Command::EnableStencil(on) => self.enable(gl, STENCIL_TEST, on),
                Command::EnableCull(on) => self.enable(gl, CULL_FACE, on),
                Command::EnablePolygonOffset(on) => self.enable(gl, POLYGON_OFFSET_FILL, on),
                Command::RasterizerDiscard(on) => {
                    self.kept.discard = on;
                    self.enable(gl, RASTERIZER_DISCARD, on);
                }
                Command::BlendFunc(sr, dr, sa, da) => (gl.BlendFuncSeparate)(sr, dr, sa, da),
                Command::BlendEquation(rgb, alpha) => (gl.BlendEquationSeparate)(rgb, alpha),
                Command::BlendColor([r, g, b, a]) => (gl.BlendColor)(r, g, b, a),
                Command::DepthMask(on) => {
                    self.kept.depth_mask = on;
                    (gl.DepthMask)(u8::from(on));
                }
                Command::DepthFunc(func) => (gl.DepthFunc)(func),
                Command::DepthRange(near, far) => (gl.DepthRangef)(near as f32, far as f32),
                Command::FrontFace(winding) => (gl.FrontFace)(winding),
                Command::CullFace(mode) => (gl.CullFace)(mode),
                Command::PolygonOffset(factor, units) => (gl.PolygonOffset)(factor as f32, units as f32),
                Command::ColorMask(mask) => {
                    self.kept.color_mask = mask;
                    let [r, g, b, a] = mask.map(u8::from);
                    (gl.ColorMask)(r, g, b, a);
                }
                Command::StencilState(v) => {
                    for (face, at) in [(FRONT, 0), (BACK, 7)] {
                        let [func, reference, mask, fail, depth_fail, pass, write] = v[at..at + 7] else { return };
                        (gl.StencilFuncSeparate)(face, func, reference as i32, mask);
                        (gl.StencilOpSeparate)(face, fail, depth_fail, pass);
                        (gl.StencilMaskSeparate)(face, write);
                        self.kept.stencil_masks[at / 7] = write;
                    }
                }
                Command::ClearColor(v) => {
                    self.kept.clear_color = v;
                    (gl.ClearColor)(v[0], v[1], v[2], v[3]);
                }
                Command::ClearDepth(v) => {
                    self.kept.clear_depth = v;
                    (gl.ClearDepthf)(v);
                }
                Command::ClearStencil(v) => {
                    self.kept.clear_stencil = v;
                    (gl.ClearStencil)(v);
                }
                Command::Clear(mask) => (gl.Clear)(mask),
                Command::ClearBuffer(buffer, at, depth, v, kind) => match (buffer, kind) {
                    (DEPTH_STENCIL, _) => (gl.ClearBufferfi)(buffer, at, depth as f32, v[0] as i32),
                    (DEPTH, _) => (gl.ClearBufferfv)(buffer, at, &(depth as f32)),
                    (STENCIL, _) | (_, 1) => (gl.ClearBufferiv)(buffer, at, v.map(|v| v as i32).as_ptr()),
                    (_, 2) => (gl.ClearBufferuiv)(buffer, at, v.map(|v| v as u32).as_ptr()),
                    _ => (gl.ClearBufferfv)(buffer, at, v.map(|v| v as f32).as_ptr()),
                },
                Command::DrawArrays(mode, first, count) => (gl.DrawArrays)(mode, first as i32, count as i32),
                Command::DrawElements(mode, count, ty, offset) => (gl.DrawElements)(mode, count as i32, ty, offset as *const c_void),
                Command::DrawArraysInstanced(mode, first, count, n) => {
                    (if v2 { gl.DrawArraysInstanced } else { gl.DrawArraysInstancedANGLE })(mode, first as i32, count as i32, n as i32);
                }
                Command::DrawElementsInstanced(mode, count, ty, offset, n) => {
                    (if v2 { gl.DrawElementsInstanced } else { gl.DrawElementsInstancedANGLE })(mode, count as i32, ty, offset as *const c_void, n as i32);
                }
                Command::BlitFramebuffer(s, d, mask, filter) => (gl.BlitFramebuffer)(s[0], s[1], s[2], s[3], d[0], d[1], d[2], d[3], mask, filter),
                Command::ReadBuffer(selection) => {
                    let selection = if selection == BACK { COLOR_ATTACHMENT0 } else { selection };
                    if self.read == self.canvas {
                        self.canvas_read = selection;
                    }
                    (gl.ReadBuffer)(selection);
                }
                Command::DrawBuffers(n, list) => {
                    let list = list.map(|b| if b == BACK { COLOR_ATTACHMENT0 } else { b });
                    if self.draw == self.canvas {
                        self.canvas_draw = list[0];
                    }
                    (if v2 { gl.DrawBuffers } else { gl.DrawBuffersEXT })(n.min(4) as i32, list.as_ptr());
                }
                Command::CreateFramebuffer => self.framebuffers.make(made, gl.GenFramebuffers),
                Command::BindFramebuffer(target, id) => {
                    let name = if id == 0 { self.canvas } else { self.framebuffers.get(id) };
                    if target != READ_FRAMEBUFFER {
                        self.draw = name;
                    }
                    if target != DRAW_FRAMEBUFFER {
                        self.read = name;
                    }
                    (gl.BindFramebuffer)(target, name);
                }
                Command::DeleteFramebuffer(id) => {
                    if let Some(name) = self.framebuffers.take(id, gl.DeleteFramebuffers) {
                        for bound in [&mut self.draw, &mut self.read] {
                            if *bound == name {
                                *bound = self.canvas;
                            }
                        }
                        self.bind_framebuffers(gl);
                    }
                }
                Command::FramebufferTexture(target, attachment, textarget, id, level) => {
                    (gl.FramebufferTexture2D)(target, attachment, textarget, self.textures.get(id), level);
                }
                Command::FramebufferTextureLayer(target, attachment, id, level, layer) => {
                    (gl.FramebufferTextureLayer)(target, attachment, self.textures.get(id), level, layer);
                }
                Command::FramebufferRenderbuffer(target, attachment, rbtarget, id) => {
                    (gl.FramebufferRenderbuffer)(target, attachment, rbtarget, self.renderbuffers.get(id));
                }
                Command::CreateRenderbuffer => self.renderbuffers.make(made, gl.GenRenderbuffers),
                Command::BindRenderbuffer(target, id) => {
                    self.renderbuffer = self.renderbuffers.get(id);
                    (gl.BindRenderbuffer)(target, self.renderbuffer);
                }
                Command::DeleteRenderbuffer(id) => {
                    if self.renderbuffers.take(id, gl.DeleteRenderbuffers) == Some(self.renderbuffer) {
                        self.renderbuffer = 0;
                    }
                }
                Command::RenderbufferStorage(target, format, w, h) => {
                    let format = if format == DEPTH_STENCIL_UNSIZED { DEPTH24_STENCIL8_FORMAT } else { format };
                    (gl.RenderbufferStorage)(target, format, w as i32, h as i32);
                }
                Command::RenderbufferMultisample(target, samples, format, w, h) => {
                    let format = if format == DEPTH_STENCIL_UNSIZED { DEPTH24_STENCIL8_FORMAT } else { format };
                    (gl.RenderbufferStorageMultisample)(target, samples as i32, format, w as i32, h as i32);
                }
                Command::CreateTexture => self.textures.make(made, gl.GenTextures),
                Command::ActiveTexture(unit) => (gl.ActiveTexture)(unit),
                Command::BindTexture(target, id) => (gl.BindTexture)(target, self.textures.get(id)),
                Command::DeleteTexture(id) => {
                    self.textures.take(id, gl.DeleteTextures);
                }
                Command::TexParameter(target, name, v) => (gl.TexParameteri)(target, name, v),
                Command::TexParameterF(target, name, v) => (gl.TexParameterf)(target, name, v as f32),
                Command::GenerateMipmap(target) => (gl.GenerateMipmap)(target),
                Command::TexImage(target, level, internal, w, h, _, format, ty, data) => {
                    let (size, unpack) = ([w as i32, h as i32, 1], Unpack { alignment: 1, ..Unpack::default() });
                    self.upload(gl, target, level, internal, size, format, ty, data.as_deref(), &unpack);
                }
                Command::TexSubImage(target, level, x, y, w, h, format, ty, data) => {
                    let (size, unpack) = ([w as i32, h as i32, 1], Unpack { alignment: 1, ..Unpack::default() });
                    if let Some(data) = arrange(&data, size, format, ty, false, &unpack) {
                        self.part(gl, target, level, [x, y, 0], size, format, ty, &data);
                    }
                }
                Command::TexImageX(target, level, internal, w, h, d, _, format, ty, data, unpack) => {
                    let size = [w, h, if three(target) { d } else { 1 }];
                    self.upload(gl, target, level, internal, size, format, ty, data.as_deref(), &unpack);
                }
                Command::TexSubImageX(target, level, x, y, z, w, h, d, format, ty, data, unpack) => {
                    let size = [w, h, if three(target) { d } else { 1 }];
                    if let Some(data) = arrange(&data, size, format, ty, three(target), &unpack) {
                        self.part(gl, target, level, [x, y, z], size, format, ty, &data);
                    }
                }
                Command::TexImageDom(target, level, internal, format, ty, w, h, d, rgba, flip, premultiply) => {
                    let size = [w as i32, h as i32, d.max(1) as i32];
                    if let Some((ty, data)) = sane(size).and_then(|_| pixels::from_rgba8(&rgba, w, h, d.max(1), format, ty, flip, premultiply)) {
                        self.image(gl, target, level, internal, size, format, ty, Some(&data));
                    }
                }
                Command::TexSubImageDom(target, level, x, y, z, w, h, d, format, ty, rgba, flip, premultiply) => {
                    let size = [w as i32, h as i32, d.max(1) as i32];
                    if let Some((ty, data)) = sane(size).and_then(|_| pixels::from_rgba8(&rgba, w, h, d.max(1), format, ty, flip, premultiply)) {
                        self.part(gl, target, level, [x, y, z], size, format, ty, &data);
                    }
                }
                Command::TexStorage(target, levels, internal, w, h, d) => {
                    if three(target) {
                        (gl.TexStorage3D)(target, levels, internal, w, h, d);
                    } else {
                        (gl.TexStorage2D)(target, levels, internal, w, h);
                    }
                }
                Command::CopyTexImage(target, level, internal, x, y, w, h, border) => (gl.CopyTexImage2D)(target, level, internal, x, y, w, h, border),
                Command::CopyTexSubImage(target, level, xo, yo, zo, x, y, w, h) => {
                    if three(target) {
                        (gl.CopyTexSubImage3D)(target, level, xo, yo, zo, x, y, w, h);
                    } else {
                        (gl.CopyTexSubImage2D)(target, level, xo, yo, x, y, w, h);
                    }
                }
                Command::CreateSampler => self.samplers.make(made, gl.GenSamplers),
                Command::DeleteSampler(id) => {
                    self.samplers.take(id, gl.DeleteSamplers);
                }
                Command::BindSampler(unit, id) => (gl.BindSampler)(unit, self.samplers.get(id)),
                Command::SamplerParameter(id, name @ (LOWEST_LOD | HIGHEST_LOD), v) => (gl.SamplerParameterf)(self.samplers.get(id), name, v as f32),
                Command::SamplerParameter(id, name, v) => (gl.SamplerParameteri)(self.samplers.get(id), name, v as i32),
                Command::FeedbackVaryings(id, names, mode) => {
                    let names: Vec<_> = names.split('\0').filter(|n| !n.is_empty()).filter_map(|n| std::ffi::CString::new(n).ok()).collect();
                    let list: Vec<_> = names.iter().map(|n| n.as_ptr()).collect();
                    (gl.TransformFeedbackVaryings)(self.programs.get(id), list.len() as i32, list.as_ptr(), mode);
                }
                Command::CreateFeedback => self.feedbacks.make(made, gl.GenTransformFeedbacks),
                Command::DeleteFeedback(id) => {
                    self.feedbacks.take(id, gl.DeleteTransformFeedbacks);
                }
                Command::BindFeedback(id) => (gl.BindTransformFeedback)(TRANSFORM_FEEDBACK, self.feedbacks.get(id)),
                Command::BeginFeedback(mode) => (gl.BeginTransformFeedback)(mode),
                Command::EndFeedback => (gl.EndTransformFeedback)(),
                Command::PauseFeedback(true) => (gl.PauseTransformFeedback)(),
                Command::PauseFeedback(false) => (gl.ResumeTransformFeedback)(),
                // Extensions are on from the start, block bindings come by
                // name (`Order::BlockBinding`), and questions as `Ask`.
                _ => {}
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn upload(&self, gl: &Gl, target: u32, level: i32, internal: u32, size: [i32; 3], format: u32, ty: u32, data: Option<&[u8]>, unpack: &Unpack) {
        match data {
            None => self.image(gl, target, level, internal, size, format, ty, None),
            Some(data) => {
                if let Some(data) = arrange(data, size, format, ty, three(target), unpack) {
                    self.image(gl, target, level, internal, size, format, ty, Some(&data));
                }
            }
        }
    }

    fn matrix(&self, gl: &Gl, location: i32, cols: u8, rows: u8, transpose: bool, v: &[f32]) {
        let set = match (cols, rows) {
            (2, 2) => gl.UniformMatrix2fv,
            (3, 3) => gl.UniformMatrix3fv,
            (4, 4) => gl.UniformMatrix4fv,
            (2, 3) => gl.UniformMatrix2x3fv,
            (3, 2) => gl.UniformMatrix3x2fv,
            (2, 4) => gl.UniformMatrix2x4fv,
            (4, 2) => gl.UniformMatrix4x2fv,
            (3, 4) => gl.UniformMatrix3x4fv,
            (4, 3) => gl.UniformMatrix4x3fv,
            _ => return,
        };
        let n = usize::from(cols) * usize::from(rows);
        unsafe { set(self.location(location), (v.len() / n) as i32, u8::from(transpose), v.as_ptr()) };
    }
}

/// `size` as an image may have it: a stream that asks for more is damaged.
fn sane(size: [i32; 3]) -> Option<[u32; 3]> {
    let [w, h, d] = size;
    ((0..=1 << 15).contains(&w) && (0..=1 << 15).contains(&h) && (0..=1 << 12).contains(&d)).then_some([w as u32, h as u32, d as u32])
}

/// GL reads a whole image from a bare pointer.
fn holds(data: &[u8], size: [i32; 3], format: u32, ty: u32) -> bool {
    sane(size).is_some_and(|[w, h, d]| pixels::holds(data, w, h, d, format, ty))
}

/// The rows of an upload one after another: GL reads exactly that much.
fn arrange(data: &[u8], size: [i32; 3], format: u32, ty: u32, three: bool, unpack: &Unpack) -> Option<Vec<u8>> {
    let [w, h, d] = sane(size)?;
    pixels::tight(data, w, h, d, format, ty, three, unpack)
}

/// Ends the running query, adds its result and starts the next one.
fn count(gl: &Gl, counter: &mut Counter, target: u32) -> Vec<u8> {
    unsafe {
        if counter.query == 0 {
            (gl.GenQueries)(1, &mut counter.query);
        } else {
            (gl.EndQuery)(target);
            let mut n = 0;
            (gl.GetQueryObjectuiv)(counter.query, QUERY_RESULT, &mut n);
            counter.total += u64::from(n);
        }
        (gl.BeginQuery)(target, counter.query);
    }
    counter.total.to_le_bytes().to_vec()
}
