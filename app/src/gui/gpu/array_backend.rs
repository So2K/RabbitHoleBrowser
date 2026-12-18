//! The GL side of the scene plan: one `GL_TEXTURE_2D_ARRAY` of 256 x 256
//! slices (tiles, layer cells, sprites), instanced rectangles drawn with
//! `texelFetch` (no filtering: every rectangle is 1:1 at whole pixels), and
//! the window texture of the compositor for the chrome strips. It borrows the
//! context of [`GlBackend`] and leaves that backend's state as it expects it.
//!
//! Pixels are the rasterizer's `u32`s uploaded as RGBA bytes (red holds
//! blue), the shader reads `.bgra`. A slice holds `0x00RRGGBB` for base tiles
//! (drawn with the alpha forced to 1) and premultiplied ARGB for layers.

use glow::HasContext;

use super::exec::{Batch, Instance, SceneBackend, Target};
use super::gl::GlBackend;
use super::scene::Blend;

const VERTEX: &str = r#"
uniform vec2 u_target;   // the surface
uniform vec2 u_offset;   // where the canvas starts in the surface
in vec4 a_rect;          // dest x, y, w, h (canvas px)
in vec4 a_src;           // src x, y, slot (negative: none), unused
in vec4 a_color;
flat out vec4 v_color;
flat out int v_slot;
out vec2 v_texel;
void main() {
    vec2 corner = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    vec2 p = a_rect.xy + corner * a_rect.zw;
    v_texel = a_src.xy + corner * a_rect.zw;
    v_color = a_color;
    v_slot = int(a_src.z + 0.5);
    vec2 s = p + u_offset;
    gl_Position = vec4(s.x / u_target.x * 2.0 - 1.0, 1.0 - s.y / u_target.y * 2.0, 0.0, 1.0);
}
"#;

const FRAGMENT: &str = r#"
#ifdef GL_ES
precision highp sampler2D;
precision highp sampler2DArray;
#endif
uniform sampler2DArray u_array;
uniform sampler2D u_window;
uniform int u_mode; // 0 array texel, 1 array texel (alpha forced to 1), 2 colour, 3 window texel
flat in vec4 v_color;
flat in int v_slot;
in vec2 v_texel;
out vec4 o_color;
void main() {
    if (u_mode == 2) { o_color = v_color; return; }
    ivec2 t = ivec2(floor(v_texel));
    vec4 c;
    if (u_mode == 3) c = texelFetch(u_window, t, 0).bgra;
    else c = texelFetch(u_array, ivec3(t, v_slot), 0).bgra;
    if (u_mode != 0) c.a = 1.0;
    o_color = c;
}
"#;

const FLOATS_PER_INSTANCE: usize = 12;

pub struct ArrayBackend {
    program: glow::Program,
    vao: glow::VertexArray,
    vbo: glow::Buffer,
    array: glow::Texture,
    window: glow::Texture,
    slots: u32,
    capacity: u32,
    u_target: Option<glow::UniformLocation>,
    u_offset: Option<glow::UniformLocation>,
    u_mode: Option<glow::UniformLocation>,
    target: (u32, u32),
    origin: (i32, i32),
    scratch: Vec<f32>,
    pub draws: u32,
    pub binds: u32,
}

/// Texture units of this backend (unit 0 stays the compositor's).
const UNIT_ARRAY: u32 = 3;
const UNIT_WINDOW: u32 = 4;

impl ArrayBackend {
    /// `capacity` slices are allocated at once. The context of `gl` must be
    /// current.
    pub fn new(gl: &GlBackend, capacity: u32) -> Result<ArrayBackend, String> {
        let ctx = gl.context();
        unsafe {
            let header = gl.shader_header();
            let program = ctx.create_program()?;
            let mut shaders = Vec::new();
            for (kind, source) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let sh = ctx.create_shader(kind)?;
                ctx.shader_source(sh, &format!("{header}{source}"));
                ctx.compile_shader(sh);
                if !ctx.get_shader_compile_status(sh) {
                    return Err(format!("array shader compile failed: {}", ctx.get_shader_info_log(sh)));
                }
                ctx.attach_shader(program, sh);
                shaders.push(sh);
            }
            ctx.bind_attrib_location(program, 0, "a_rect");
            ctx.bind_attrib_location(program, 1, "a_src");
            ctx.bind_attrib_location(program, 2, "a_color");
            ctx.link_program(program);
            if !ctx.get_program_link_status(program) {
                return Err(format!("array shader link failed: {}", ctx.get_program_info_log(program)));
            }
            for s in shaders {
                ctx.detach_shader(program, s);
                ctx.delete_shader(s);
            }
            ctx.use_program(Some(program));
            ctx.uniform_1_i32(ctx.get_uniform_location(program, "u_array").as_ref(), UNIT_ARRAY as i32);
            ctx.uniform_1_i32(ctx.get_uniform_location(program, "u_window").as_ref(), UNIT_WINDOW as i32);
            let vao = ctx.create_vertex_array()?;
            let vbo = ctx.create_buffer()?;
            ctx.bind_vertex_array(Some(vao));
            ctx.bind_buffer(glow::ARRAY_BUFFER, Some(vbo));
            let stride = (FLOATS_PER_INSTANCE * 4) as i32;
            for i in 0..3u32 {
                ctx.enable_vertex_attrib_array(i);
                ctx.vertex_attrib_pointer_f32(i, 4, glow::FLOAT, false, stride, (i * 16) as i32);
                ctx.vertex_attrib_divisor(i, 1);
            }
            let array = ctx.create_texture()?;
            ctx.active_texture(glow::TEXTURE0 + UNIT_ARRAY);
            ctx.bind_texture(glow::TEXTURE_2D_ARRAY, Some(array));
            ctx.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_MIN_FILTER, glow::NEAREST as i32);
            ctx.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_MAG_FILTER, glow::NEAREST as i32);
            ctx.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE as i32);
            ctx.tex_parameter_i32(glow::TEXTURE_2D_ARRAY, glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE as i32);
            let layers = capacity.max(1) as i32;
            let max_layers = ctx.get_parameter_i32(glow::MAX_ARRAY_TEXTURE_LAYERS);
            if layers > max_layers {
                return Err(format!("{layers} slices exceed the {max_layers} array layers of this GPU"));
            }
            ctx.tex_image_3d(glow::TEXTURE_2D_ARRAY, 0, glow::RGBA8 as i32, 256, 256, layers, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(None));
            ctx.active_texture(glow::TEXTURE0);
            let ab = ArrayBackend {
                program,
                vao,
                vbo,
                array,
                window: array,
                slots: 0,
                capacity: layers as u32,
                u_target: ctx.get_uniform_location(program, "u_target"),
                u_offset: ctx.get_uniform_location(program, "u_offset"),
                u_mode: ctx.get_uniform_location(program, "u_mode"),
                target: (1, 1),
                origin: (0, 0),
                scratch: Vec::new(),
                draws: 0,
                binds: 0,
            };
            Ok(ab)
        }
    }

    /// Prepare one frame: the surface size, where the canvas sits in it, and
    /// the window texture (the compositor's) the strips read.
    pub fn frame<'a>(&'a mut self, gl: &'a GlBackend, surface: (u32, u32), origin: (i32, i32), window: Option<glow::Texture>) -> Pass<'a> {
        if let Some(w) = window {
            self.window = w;
        }
        self.draws = 0;
        self.binds = 0;
        Pass { be: self, gl, surface, origin, has_window: window.is_some() }
    }
}

/// An [`ArrayBackend`] drawing one frame into the bound framebuffer.
pub struct Pass<'a> {
    be: &'a mut ArrayBackend,
    gl: &'a GlBackend,
    surface: (u32, u32),
    origin: (i32, i32),
    has_window: bool,
}

fn rgba(color: u32, blend: Blend) -> [f32; 4] {
    let c = |s: u32| ((color >> s) & 255) as f32 / 255.0;
    match blend {
        Blend::Opaque => [c(16), c(8), c(0), 1.0],
        Blend::Over => [c(16), c(8), c(0), c(24)],
    }
}

impl SceneBackend for Pass<'_> {
    fn reserve_slots(&mut self, n: u32) {
        self.be.slots = self.be.slots.max(n.min(self.be.capacity));
    }

    fn upload(&mut self, slot: u32, w: u32, h: u32, pixels: &[u32], stride: usize) {
        if w == 0 || h == 0 || slot >= self.be.capacity {
            return;
        }
        let needed = (h as usize - 1) * stride + w as usize;
        if stride < w as usize || pixels.len() < needed {
            return;
        }
        // SAFETY: `pixels` is a live slice; the byte view covers exactly its first `needed` u32s.
        let bytes = unsafe { std::slice::from_raw_parts(pixels.as_ptr() as *const u8, needed * 4) };
        let ctx = self.gl.context();
        unsafe {
            ctx.active_texture(glow::TEXTURE0 + UNIT_ARRAY);
            ctx.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.be.array));
            ctx.pixel_store_i32(glow::UNPACK_ROW_LENGTH, stride as i32);
            ctx.tex_sub_image_3d(glow::TEXTURE_2D_ARRAY, 0, 0, 0, slot as i32, w as i32, h as i32, 1, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(bytes)));
            ctx.pixel_store_i32(glow::UNPACK_ROW_LENGTH, 0);
            ctx.active_texture(glow::TEXTURE0);
        }
    }

    fn begin(&mut self, target: (u32, u32)) {
        self.be.target = target;
        self.be.origin = self.origin;
        let ctx = self.gl.context();
        unsafe {
            ctx.use_program(Some(self.be.program));
            ctx.bind_vertex_array(Some(self.be.vao));
            ctx.bind_buffer(glow::ARRAY_BUFFER, Some(self.be.vbo));
            ctx.disable(glow::SCISSOR_TEST);
            ctx.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            ctx.uniform_2_f32(self.be.u_target.as_ref(), self.surface.0 as f32, self.surface.1 as f32);
            ctx.uniform_2_f32(self.be.u_offset.as_ref(), self.origin.0 as f32, self.origin.1 as f32);
            ctx.active_texture(glow::TEXTURE0 + UNIT_ARRAY);
            ctx.bind_texture(glow::TEXTURE_2D_ARRAY, Some(self.be.array));
            if self.has_window {
                ctx.active_texture(glow::TEXTURE0 + UNIT_WINDOW);
                ctx.bind_texture(glow::TEXTURE_2D, Some(self.be.window));
            }
            ctx.active_texture(glow::TEXTURE0);
        }
    }

    fn draw(&mut self, b: &Batch) {
        if b.instances.is_empty() || (b.target == Target::Window && !self.has_window) {
            return;
        }
        let ctx = self.gl.context();
        let s = &mut self.be.scratch;
        s.clear();
        for i in b.instances {
            let c = if i.slot < 0 && b.target == Target::Array { rgba(i.color, b.blend) } else { [0.0; 4] };
            s.extend_from_slice(&[i.dest.x as f32, i.dest.y as f32, i.dest.w as f32, i.dest.h as f32, i.src.0 as f32, i.src.1 as f32, i.slot as f32, 0.0, c[0], c[1], c[2], c[3]]);
        }
        // SAFETY: the byte view covers the floats just written.
        let bytes = unsafe { std::slice::from_raw_parts(s.as_ptr() as *const u8, s.len() * 4) };
        unsafe {
            match b.blend {
                Blend::Opaque => ctx.disable(glow::BLEND),
                Blend::Over => ctx.enable(glow::BLEND),
            }
            let mode = |i: &Instance| match (b.target, i.slot < 0, b.blend) {
                (Target::Window, _, _) => 3,
                (Target::Array, true, _) => 2,
                (Target::Array, false, Blend::Opaque) => 1,
                (Target::Array, false, Blend::Over) => 0,
            };
            // A batch is one blend; solids and textures differ by mode, so
            // split runs of one mode (colours are usually few and grouped).
            ctx.buffer_data_u8_slice(glow::ARRAY_BUFFER, bytes, glow::STREAM_DRAW);
            let stride = (FLOATS_PER_INSTANCE * 4) as i32;
            let (mut start, n) = (0usize, b.instances.len());
            while start < n {
                let m = mode(&b.instances[start]);
                let mut end = start + 1;
                while end < n && mode(&b.instances[end]) == m {
                    end += 1;
                }
                ctx.uniform_1_i32(self.be.u_mode.as_ref(), m);
                for a in 0..3u32 {
                    ctx.vertex_attrib_pointer_f32(a, 4, glow::FLOAT, false, stride, start as i32 * stride + (a * 16) as i32);
                }
                ctx.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, (end - start) as i32);
                self.be.draws += 1;
                start = end;
            }
            self.be.binds += 1;
        }
    }

    fn end(&mut self) {
        let ctx = self.gl.context();
        unsafe {
            ctx.disable(glow::BLEND);
            ctx.active_texture(glow::TEXTURE0);
            ctx.bind_buffer(glow::ARRAY_BUFFER, None);
        }
    }
}
