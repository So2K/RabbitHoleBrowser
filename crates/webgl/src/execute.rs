//! Runs one [`Command`], and records it for a context that draws elsewhere.

use crate::{ActiveInfo, Command, Context, Error, Order, Result, Wire};

/// What a command returned.
#[derive(Debug)]
pub enum Reply {
    Void,
    Number(f64),
    Bool(bool),
    Text(String),
    Bytes(Vec<u8>),
    Infos(Vec<ActiveInfo>),
    Values(Vec<f32>),
    Doubles(Vec<f64>),
}

impl Context {
    pub fn execute(&mut self, command: Command) -> Result<Reply> {
        execute(self, command)
    }
}

/// The orders of one context, for the process that draws it.
///
/// The context itself is a shadow ([`Context::set_shadow`]): a command is
/// written down before it runs, and struck out if it fails.
pub struct Recording {
    context: u32,
    orders: Vec<u8>,
}

/// A command that was written down and has not run yet.
pub struct Entry {
    at: usize,
    links: Option<u32>,
    block: Option<(u32, u32, u32)>,
}

impl Recording {
    pub fn new(context: u32) -> Recording {
        Recording { context, orders: Vec::new() }
    }

    pub fn write(&mut self, order: &Order) {
        order.put(&mut self.orders);
    }

    /// The orders so far, which are forgotten.
    pub fn take(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.orders)
    }

    pub fn len(&self) -> usize {
        self.orders.len()
    }

    pub fn is_empty(&self) -> bool {
        self.orders.is_empty()
    }

    /// `None` for a command that the drawing side need not know of.
    pub fn begin(&mut self, command: &Command) -> Option<Entry> {
        if command.asks() || matches!(command, Command::EnableExtension(_)) {
            return None;
        }
        let at = self.orders.len();
        2u8.put(&mut self.orders);
        [self.context, 0].put(&mut self.orders);
        command.put(&mut self.orders);
        Some(Entry {
            at,
            links: if let Command::LinkProgram(p) = command { Some(*p) } else { None },
            block: if let Command::UniformBlockBinding(p, index, binding) = command { Some((*p, *index, *binding)) } else { None },
        })
    }

    /// The command ran on `shadow` with this result.
    pub fn end(&mut self, entry: Entry, shadow: &Context, result: &Result<Reply>) {
        let Ok(reply) = result else {
            self.orders.truncate(entry.at);
            return;
        };
        if let Some((program, index, binding)) = entry.block {
            // Both sides may number the blocks differently.
            self.orders.truncate(entry.at);
            if let Ok(name) = shadow.active_uniform_block_name(program, index) {
                self.write(&Order::BlockBinding(self.context, program, name, binding));
            }
            return;
        }
        if let Some(program) = entry.links {
            // The page may know the locations that the shadow chose.
            self.orders.truncate(entry.at);
            for a in shadow.active_attributes(program).unwrap_or_default() {
                if let Ok(location @ 0..) = shadow.get_attrib_location(program, &a.name) {
                    self.write(&Order::Run(self.context, Command::BindAttrib(program, location as u32, a.name), 0));
                }
            }
            self.write(&Order::Run(self.context, Command::LinkProgram(program), 0));
            let uniforms = shadow.active_uniforms(program).unwrap_or_default().into_iter();
            let all = uniforms.filter_map(|u| Some((u.name.clone(), shadow.get_uniform_location(program, &u.name).ok()??, u.size.max(1) as u32)));
            self.write(&Order::Uniforms(self.context, program, all.collect()));
            return;
        }
        if let Reply::Number(made) = reply {
            self.orders[entry.at + 5..entry.at + 9].copy_from_slice(&(*made as u32).to_le_bytes());
        }
    }
}

fn execute(ctx: &mut Context, command: Command) -> Result<Reply> {
    if !command.leaves_draws_waiting() {
        ctx.flush();
    }
    Ok(match command {
            Command::CreateShader(kind) => Reply::Number(ctx.create_shader(kind)? as f64),
            Command::ShaderSource(id, source) => {
                ctx.shader_source(id, &source)?;
                Reply::Void
            }
            Command::CompileShader(id) => {
                ctx.compile_shader(id)?;
                Reply::Void
            }
            Command::ShaderStatus(id) => Reply::Bool(ctx.shader_compile_status(id)?),
            Command::ShaderLog(id) => Reply::Text(ctx.shader_info_log(id)?.to_string()),
            Command::IsShader(id) => Reply::Bool(ctx.shader_compile_status(id).is_ok()),
            Command::GetShaderSource(id) => Reply::Text(ctx.shader_source_text(id)?.to_string()),
            Command::DeleteShader(id) => {
                ctx.delete_shader(id)?;
                Reply::Void
            }
            Command::CreateProgram => Reply::Number(ctx.create_program() as f64),
            Command::DetachShader(p, s) => {
                ctx.detach_shader(p, s)?;
                Reply::Void
            }
            Command::AttachShader(p, s) => {
                ctx.attach_shader(p, s)?;
                Reply::Void
            }
            Command::LinkProgram(p) => {
                ctx.link_program(p)?;
                Reply::Void
            }
            Command::ProgramStatus(p) => Reply::Bool(ctx.program_link_status(p)?),
            Command::ValidateProgram(p) => {
                ctx.validate_program(p)?;
                Reply::Void
            }
            Command::ProgramValidationStatus(p) => Reply::Bool(ctx.program_validation_status(p)?),
            Command::ProgramLog(p) => Reply::Text(ctx.program_info_log(p)?.to_string()),
            Command::IsProgram(p) => Reply::Bool(ctx.program_link_status(p).is_ok()),
            Command::UseProgram(p) => {
                ctx.use_program(p)?;
                Reply::Void
            }
            Command::DeleteProgram(p) => {
                ctx.delete_program(p)?;
                Reply::Void
            }
            Command::AttribLocation(p, name) => {
                Reply::Number(ctx.get_attrib_location(p, &name)? as f64)
            }
            Command::BindAttrib(p, index, name) => {
                ctx.bind_attrib_location(p, index, &name)?;
                Reply::Void
            }
            Command::UniformLocation(p, name) => {
                Reply::Number(ctx.get_uniform_location(p, &name)?.unwrap_or(-1) as f64)
            }
            Command::Uniform(location, components, values) => {
                ctx.uniform_f32_components(location, components, &values)?;
                Reply::Void
            }
            Command::UniformV(location, components, kind, values) => {
                ctx.uniform_values(location, components, kind, &values)?;
                Reply::Void
            }
            Command::MatrixV(location, cols, rows, transpose, values) => {
                ctx.uniform_matrix(location, cols, rows, transpose, &values)?;
                Reply::Void
            }
            Command::Matrix(location, dimension, transpose, values) => {
                match dimension {
                    2 => ctx.uniform_matrix2fv(location, transpose, &values)?,
                    3 => ctx.uniform_matrix3fv(location, transpose, &values)?,
                    4 => ctx.uniform_matrix4fv(location, transpose, &values)?,
                    _ => return Err(Error::InvalidValue),
                }
                Reply::Void
            }
            Command::CreateVertexArray => Reply::Number(ctx.create_vertex_array()? as f64),
            Command::BindVertexArray(id) => {
                ctx.bind_vertex_array(id)?;
                Reply::Void
            }
            Command::DeleteVertexArray(id) => {
                ctx.delete_vertex_array(id)?;
                Reply::Void
            }
            Command::IsVertexArray(id) => Reply::Bool(ctx.is_vertex_array(id)),
            Command::CreateBuffer => Reply::Number(ctx.create_buffer() as f64),
            Command::BindBuffer(target, buffer) => {
                ctx.bind_buffer(target, buffer)?;
                Reply::Void
            }
            Command::BufferData(target, bytes) => {
                ctx.buffer_data(target, &bytes)?;
                Reply::Void
            }
            Command::BufferSize(target, size) => {
                ctx.buffer_data_size(target, size)?;
                Reply::Void
            }
            Command::BufferSubData(target, offset, bytes) => {
                ctx.buffer_sub_data(target, offset, &bytes)?;
                Reply::Void
            }
            Command::DeleteBuffer(id) => {
                ctx.delete_buffer(id)?;
                Reply::Void
            }
            Command::AttribPointer(index, size, ty, normalize, stride, offset) => {
                ctx.vertex_attrib_pointer(index, size, ty, normalize, stride, offset)?;
                Reply::Void
            }
            Command::AttribIPointer(index, size, ty, stride, offset) => {
                ctx.vertex_attrib_i_pointer(index, size, ty, stride, offset)?;
                Reply::Void
            }
            Command::AttribI(index, value, signed) => {
                ctx.vertex_attrib_int(index, value, signed)?;
                Reply::Void
            }
            Command::EnableAttrib(index, enabled) => {
                ctx.enable_vertex_attrib_array(index, enabled)?;
                Reply::Void
            }
            Command::Attrib(index, value) => {
                ctx.vertex_attrib(index, value)?;
                Reply::Void
            }
            Command::Viewport(x, y, w, h) => {
                ctx.viewport(x, y, w, h)?;
                Reply::Void
            }
            Command::Scissor(x, y, w, h) => {
                ctx.scissor(x, y, w, h)?;
                Reply::Void
            }
            Command::EnableScissor(enabled) => {
                ctx.enable_scissor(enabled);
                Reply::Void
            }
            Command::EnableDepth(enabled) => {
                ctx.enable_depth_test(enabled);
                Reply::Void
            }
            Command::EnableBlend(enabled) => {
                ctx.enable_blend(enabled);
                Reply::Void
            }
            Command::BlendFunc(sr, dr, sa, da) => {
                ctx.blend_func_separate(sr, dr, sa, da)?;
                Reply::Void
            }
            Command::BlendEquation(rgb, alpha) => {
                ctx.blend_equation_separate(rgb, alpha)?;
                Reply::Void
            }
            Command::BlendColor(color) => {
                ctx.blend_color(color);
                Reply::Void
            }
            Command::DepthMask(enabled) => {
                ctx.depth_mask(enabled);
                Reply::Void
            }
            Command::DepthFunc(func) => {
                ctx.depth_func(func)?;
                Reply::Void
            }
            Command::FrontFace(winding) => {
                ctx.front_face(winding)?;
                Reply::Void
            }
            Command::ColorMask(mask) => {
                ctx.color_mask(mask);
                Reply::Void
            }
            Command::ClearColor(color) => {
                ctx.clear_color(color);
                Reply::Void
            }
            Command::ClearDepth(value) => {
                ctx.clear_depth(value);
                Reply::Void
            }
            Command::Clear(mask) => {
                ctx.clear(mask)?;
                Reply::Void
            }
            Command::AttribDivisor(index, divisor) => {
                ctx.vertex_attrib_divisor(index, divisor)?;
                Reply::Void
            }
            Command::DrawArraysInstanced(mode, first, count, instances) => {
                ctx.draw_arrays_instanced(mode, first, count, instances)?;
                Reply::Void
            }
            Command::DrawElementsInstanced(mode, count, kind, offset, instances) => {
                ctx.draw_elements_instanced(mode, count, kind, offset, instances)?;
                Reply::Void
            }
            Command::DrawArrays(mode, first, count) => {
                ctx.draw_arrays(mode, first, count)?;
                Reply::Void
            }
            Command::DrawElements(mode, count, ty, offset) => {
                ctx.draw_elements(mode, count, ty, offset)?;
                Reply::Void
            }
            Command::ReadPixelsWide(x, y, w, h) => Reply::Bytes(ctx.read_pixels_wide(x, y, w, h)?),
            Command::ReadKind => Reply::Number(ctx.read_buffer_kind_code() as f64),
            Command::ReadPixels(x, y, w, h) => {
                let mut bytes = ctx.read_pixels(x, y, w, h)?;
                if !ctx.alpha_channel && ctx.reads_default_framebuffer() {
                    let (bw, bh) = ctx.dimensions();
                    for (i, pixel) in bytes.chunks_exact_mut(4).enumerate() {
                        let px = x as i64 + (i % w.max(1) as usize) as i64;
                        let py = y as i64 + (i / w.max(1) as usize) as i64;
                        if px >= 0 && py >= 0 && px < bw as i64 && py < bh as i64 {
                            pixel[3] = 255;
                        }
                    }
                }
                Reply::Bytes(bytes)
            }
            Command::BlitFramebuffer(source, destination, mask, filter) => {
                ctx.blit_framebuffer(source, destination, mask, filter)?;
                Reply::Void
            }
            Command::ReadBuffer(selection) => {
                ctx.read_buffer_select(selection)?;
                Reply::Void
            }
            Command::DrawBuffers(count, list) => {
                if count > 4 {
                    return Err(Error::InvalidValue);
                }
                ctx.draw_buffers(&list[..count as usize])?;
                Reply::Void
            }
            Command::DrawBufferAt(i) => Reply::Number(ctx.draw_buffer_selection_at(i as usize)? as f64),
            Command::FramebufferTextureLayer(target, attachment, texture, level, layer) => {
                ctx.framebuffer_texture_layer(target, attachment, texture, level, layer)?;
                Reply::Void
            }
            Command::RenderbufferMultisample(target, samples, format, w, h) => {
                ctx.renderbuffer_storage_multisample(target, samples, format, w, h)?;
                Reply::Void
            }
            Command::BufferSelection(read) => Reply::Number(if read {
                ctx.read_buffer_selection()?
            } else { ctx.draw_buffer_selection()? } as f64),
            Command::Width => Reply::Number(ctx.dimensions().0 as f64),
            Command::Height => Reply::Number(ctx.dimensions().1 as f64),
            Command::ReadWidth => Reply::Number(ctx.read_dimensions()?.0 as f64),
            Command::ReadHeight => Reply::Number(ctx.read_dimensions()?.1 as f64),
            Command::CreateFramebuffer => Reply::Number(ctx.create_framebuffer() as f64),
            Command::BindFramebuffer(target, id) => {
                ctx.bind_framebuffer(target, id)?;
                Reply::Void
            }
            Command::DeleteFramebuffer(id) => {
                ctx.delete_framebuffer(id)?;
                Reply::Void
            }
            Command::CheckFramebuffer(target) => {
                Reply::Number(ctx.check_framebuffer_status(target)? as f64)
            }
            Command::FramebufferTexture(target, attachment, textarget, id, level) => {
                ctx.framebuffer_texture_2d(target, attachment, textarget, id, level)?;
                Reply::Void
            }
            Command::FramebufferRenderbuffer(target, attachment, rbtarget, id) => {
                ctx.framebuffer_renderbuffer(target, attachment, rbtarget, id)?;
                Reply::Void
            }
            Command::FramebufferAttachment(target, attachment, pname) => Reply::Number(
                ctx.framebuffer_attachment_parameter(target, attachment, pname)? as f64,
            ),
            Command::FramebufferBits(pname) => Reply::Number(ctx.framebuffer_bits(pname)? as f64),
            Command::CreateRenderbuffer => Reply::Number(ctx.create_renderbuffer() as f64),
            Command::BindRenderbuffer(target, id) => {
                ctx.bind_renderbuffer(target, id)?;
                Reply::Void
            }
            Command::DeleteRenderbuffer(id) => {
                ctx.delete_renderbuffer(id)?;
                Reply::Void
            }
            Command::RenderbufferStorage(target, format, width, height) => {
                ctx.renderbuffer_storage(target, format, width, height)?;
                Reply::Void
            }
            Command::RenderbufferParameter(target, pname) => {
                Reply::Number(ctx.renderbuffer_parameter(target, pname)? as f64)
            }
            Command::ActiveAttribs(p) => Reply::Infos(ctx.active_attributes(p)?),
            Command::ActiveUniforms(p) => Reply::Infos(ctx.active_uniforms(p)?),
            Command::GetUniform(p, location) => {
                let mut values = ctx.get_uniform_numbers(p, location)?;
                values.insert(0, ctx.get_uniform_kind(p, location)? as f64);
                Reply::Doubles(values)
            }
            Command::UniformI(location, values) => {
                ctx.uniform_i32(location, &values)?;
                Reply::Void
            }
            Command::CreateTexture => Reply::Number(ctx.create_texture() as f64),
            Command::ActiveTexture(unit) => {
                ctx.active_texture(unit)?;
                Reply::Void
            }
            Command::BindTexture(target, id) => {
                ctx.bind_texture(target, id)?;
                Reply::Void
            }
            Command::DeleteTexture(id) => {
                ctx.delete_texture(id)?;
                Reply::Void
            }
            Command::TexParameterF(target, name, value) => {
                ctx.tex_parameter(target, name, value as f32, value as i32)?;
                Reply::Void
            }
            Command::FragDataLocation(p, name) => Reply::Number(ctx.frag_data_location(p, &name)? as f64),
            Command::ClearBuffer(buffer, drawbuffer, depth, values, kind) => {
                ctx.clear_buffer(buffer, drawbuffer, &values, depth as f32, kind)?;
                Reply::Void
            }
            Command::CopyBufferSubData(read, write, from, to, size) => {
                ctx.copy_buffer_sub_data(read, write, from as i64, to as i64, size as i64)?;
                Reply::Void
            }
            Command::GetBufferSubData(target, offset, len) => Reply::Bytes(ctx.get_buffer_sub_data(target, offset as i64, len as usize)?),
            Command::EnableExtension(name) => {
                ctx.enable_extension(&name);
                Reply::Void
            }
            Command::CreateSampler => Reply::Number(ctx.create_sampler() as f64),
            Command::DeleteSampler(id) => {
                ctx.delete_sampler(id);
                Reply::Void
            }
            Command::BindSampler(unit, id) => {
                ctx.bind_sampler(unit, id)?;
                Reply::Void
            }
            Command::SamplerParameter(id, pname, value) => {
                ctx.sampler_parameter(id, pname, value as f32, value as i32)?;
                Reply::Void
            }
            Command::GetSamplerParameter(id, pname) => Reply::Number(ctx.sampler_parameter_value(id, pname)?),
            Command::SamplesPassed => Reply::Number(ctx.samples_passed() as f64),
            Command::BindBufferRange(target, index, id, offset, size) => {
                ctx.bind_buffer_range(target, index, id, offset as i64, size as i64)?;
                Reply::Void
            }
            Command::IndexedParameter(pname, index) => Reply::Number(ctx.indexed_parameter(pname, index)?),
            Command::UniformBlockCount(p) => Reply::Number(ctx.active_uniform_block_count(p)? as f64),
            Command::UniformBlockIndex(p, name) => Reply::Number(ctx.uniform_block_index(p, &name)? as f64),
            Command::UniformBlockName(p, index) => Reply::Text(ctx.active_uniform_block_name(p, index)?),
            Command::UniformBlockParameter(p, index, pname) => Reply::Doubles(ctx.active_uniform_block_parameter(p, index, pname)?),
            Command::UniformBlockBinding(p, index, binding) => {
                ctx.uniform_block_binding(p, index, binding)?;
                Reply::Void
            }
            Command::UniformIndices(p, names) => {
                let names: Vec<String> = names.split('\u{0}').map(str::to_string).collect();
                Reply::Doubles(ctx.uniform_indices(p, &names)?.into_iter().map(|i| i as f64).collect())
            }
            Command::ActiveUniformsParameter(p, indices, pname) => {
                let indices: Vec<u32> = indices.into_iter().map(|i| i as u32).collect();
                Reply::Doubles(ctx.active_uniforms_parameter(p, &indices, pname)?)
            }
            Command::FeedbackVaryings(p, names, mode) => {
                let names: Vec<String> = if names.is_empty() { Vec::new() } else { names.split('\u{0}').map(str::to_string).collect() };
                ctx.transform_feedback_varyings(p, names, mode)?;
                Reply::Void
            }
            Command::FeedbackVarying(p, index) => Reply::Infos(vec![ctx.transform_feedback_varying(p, index)?]),
            Command::FeedbackVaryingCount(p) => {
                let (n, mode) = ctx.transform_feedback_varying_count(p)?;
                Reply::Doubles(vec![n as f64, mode as f64])
            }
            Command::CreateFeedback => Reply::Number(ctx.create_transform_feedback() as f64),
            Command::DeleteFeedback(id) => {
                ctx.delete_transform_feedback(id)?;
                Reply::Void
            }
            Command::BindFeedback(id) => {
                ctx.bind_transform_feedback(id)?;
                Reply::Void
            }
            Command::BeginFeedback(mode) => {
                ctx.begin_transform_feedback(mode)?;
                Reply::Void
            }
            Command::EndFeedback => {
                ctx.end_transform_feedback()?;
                Reply::Void
            }
            Command::PauseFeedback(pause) => {
                ctx.pause_transform_feedback(pause)?;
                Reply::Void
            }
            Command::FeedbackPrimitives => Reply::Number(ctx.feedback_primitives() as f64),
            Command::RasterizerDiscard(on) => {
                ctx.enable_rasterizer_discard(on);
                Reply::Void
            }
            Command::EnableCull(on) => {
                ctx.enable_cull_face(on);
                Reply::Void
            }
            Command::CullFace(mode) => {
                ctx.cull_face(mode)?;
                Reply::Void
            }
            Command::EnablePolygonOffset(on) => {
                ctx.enable_polygon_offset(on);
                Reply::Void
            }
            Command::PolygonOffset(f, u) => {
                ctx.polygon_offset_values(f as f32, u as f32);
                Reply::Void
            }
            Command::DepthRange(n, f) => {
                ctx.depth_range(n as f32, f as f32)?;
                Reply::Void
            }
            Command::EnableStencil(on) => {
                ctx.enable_stencil(on);
                Reply::Void
            }
            Command::StencilState(v) => {
                ctx.stencil_state([[v[0], v[1], v[2], v[3], v[4], v[5], v[6]], [v[7], v[8], v[9], v[10], v[11], v[12], v[13]]]);
                Reply::Void
            }
            Command::ClearStencil(v) => {
                ctx.clear_stencil_value(v);
                Reply::Void
            }
            Command::GenerateMipmap(target) => {
                ctx.generate_mipmap(target)?;
                Reply::Void
            }
            Command::TexStorage(target, levels, internal, w, h, d) => {
                ctx.tex_storage(target, levels, internal, w, h, d)?;
                Reply::Void
            }
            Command::CopyTexImage(target, level, internal, x, y, w, h, border) => {
                ctx.copy_tex_image_2d(target, level, internal, x, y, w, h, border)?;
                Reply::Void
            }
            Command::CopyTexSubImage(target, level, xo, yo, zo, x, y, w, h) => {
                ctx.copy_tex_sub_image(target, level, xo, yo, zo, x, y, w, h)?;
                Reply::Void
            }
            Command::TexImageX(target, level, internal, w, h, d, border, format, ty, data, unpack) => {
                ctx.tex_image(target, level, internal, w, h, d, border, format, ty, data.as_deref(), &unpack)?;
                Reply::Void
            }
            Command::TexSubImageX(target, level, x, y, z, w, h, d, format, ty, data, unpack) => {
                ctx.tex_sub_image(target, level, x, y, z, w, h, d, format, ty, &data, &unpack)?;
                Reply::Void
            }
            Command::TexImageDom(target, level, internal, format, ty, w, h, d, rgba, flip, premultiply) => {
                ctx.tex_image_rgba8(target, level, internal, format, ty, w, h, d, &rgba, flip, premultiply)?;
                Reply::Void
            }
            Command::TexSubImageDom(target, level, x, y, z, w, h, d, format, ty, rgba, flip, premultiply) => {
                ctx.tex_sub_image_rgba8(target, level, x, y, z, w, h, d, format, ty, &rgba, flip, premultiply)?;
                Reply::Void
            }
            Command::TexParameter(target, name, value) => {
                ctx.tex_parameter_i(target, name, value)?;
                Reply::Void
            }
            Command::GetTexParameter(target, name) => {
                Reply::Number(ctx.texture_parameter_value(target, name)?)
            }
            Command::TexImage(target, level, internal, w, h, border, format, ty, data) => {
                ctx.tex_image_2d(
                    target,
                    level,
                    internal,
                    w,
                    h,
                    border,
                    format,
                    ty,
                    data.as_deref(),
                )?;
                Reply::Void
            }
            Command::TexSubImage(target, level, x, y, w, h, format, ty, data) => {
                ctx.tex_sub_image_2d(target, level, x, y, w, h, format, ty, &data)?;
                Reply::Void
            }
    })
}
