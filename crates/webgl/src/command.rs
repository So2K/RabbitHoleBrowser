//! The commands a page gives a context, as values: they can be recorded and
//! sent to another process, which draws them with the graphics card.

use crate::Unpack;

/// A value in a recorded stream (little endian, lengths before sequences).
pub trait Wire: Sized {
    fn put(&self, out: &mut Vec<u8>);
    fn take(from: &mut &[u8]) -> Option<Self>;
}

fn bytes<'a>(from: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (head, rest) = from.split_at_checked(n)?;
    *from = rest;
    Some(head)
}

macro_rules! numbers {
    ($($t:ty),*) => {$(
        impl Wire for $t {
            fn put(&self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                Some(<$t>::from_le_bytes(bytes(from, size_of::<$t>())?.try_into().ok()?))
            }
        }
        impl Wire for Vec<$t> {
            fn put(&self, out: &mut Vec<u8>) {
                (self.len() as u32).put(out);
                for v in self {
                    v.put(out);
                }
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                let n = u32::take(from)? as usize;
                let all = bytes(from, n.checked_mul(size_of::<$t>())?)?;
                Some(all.chunks_exact(size_of::<$t>()).map(|b| <$t>::from_le_bytes(b.try_into().expect("whole chunks"))).collect())
            }
        }
    )*};
}
numbers!(i32, u32, u64, f32, f64);

impl Wire for u8 {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(*self);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(bytes(from, 1)?[0])
    }
}
impl Wire for bool {
    fn put(&self, out: &mut Vec<u8>) {
        out.push(u8::from(*self));
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        match u8::take(from)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl Wire for usize {
    fn put(&self, out: &mut Vec<u8>) {
        (*self as u64).put(out);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        u64::take(from)?.try_into().ok()
    }
}
impl Wire for Vec<u8> {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend_from_slice(self);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let n = u32::take(from)? as usize;
        Some(bytes(from, n)?.to_vec())
    }
}
impl Wire for String {
    fn put(&self, out: &mut Vec<u8>) {
        (self.len() as u32).put(out);
        out.extend_from_slice(self.as_bytes());
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        String::from_utf8(Vec::take(from)?).ok()
    }
}
impl Wire for Option<Vec<u8>> {
    fn put(&self, out: &mut Vec<u8>) {
        self.is_some().put(out);
        if let Some(v) = self {
            v.put(out);
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(if bool::take(from)? { Some(Vec::take(from)?) } else { None })
    }
}
impl<T: Wire + Copy + Default, const N: usize> Wire for [T; N] {
    fn put(&self, out: &mut Vec<u8>) {
        for v in self {
            v.put(out);
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let mut all = [T::default(); N];
        for v in &mut all {
            *v = T::take(from)?;
        }
        Some(all)
    }
}
impl Wire for Unpack {
    fn put(&self, out: &mut Vec<u8>) {
        [self.alignment, self.row_length, self.image_height, self.skip_pixels, self.skip_rows, self.skip_images].put(out);
        [self.flip_y, self.premultiply].put(out);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let [alignment, row_length, image_height, skip_pixels, skip_rows, skip_images] = <[u32; 6]>::take(from)?;
        let [flip_y, premultiply] = <[bool; 2]>::take(from)?;
        Some(Unpack { alignment, row_length, image_height, skip_pixels, skip_rows, skip_images, flip_y, premultiply })
    }
}

macro_rules! commands {
    ($($(#[$doc:meta])* $name:ident $(($($field:ident: $t:ty),*))?,)*) => {
        #[derive(Clone, Debug)]
        pub enum Command {
            $($(#[$doc])* $name $(($($t),*))?,)*
        }
        #[repr(u16)]
        enum Code {
            $($name,)*
        }
        impl Wire for Command {
            fn put(&self, out: &mut Vec<u8>) {
                match self {
                    $(Self::$name $(($($field),*))? => {
                        out.extend_from_slice(&(Code::$name as u16).to_le_bytes());
                        $($($field.put(out);)*)?
                    })*
                }
            }
            fn take(from: &mut &[u8]) -> Option<Self> {
                let code = u16::from_le_bytes(bytes(from, 2)?.try_into().ok()?);
                $(if code == Code::$name as u16 {
                    return Some(Self::$name $(($(<$t as Wire>::take(from)?),*))?);
                })*
                None
            }
        }
    };
}

commands! {
    CreateShader(a: u32),
    ShaderSource(a: u32, b: String),
    CompileShader(a: u32),
    ShaderStatus(a: u32),
    ShaderLog(a: u32),
    IsShader(a: u32),
    GetShaderSource(a: u32),
    DeleteShader(a: u32),
    CreateProgram,
    AttachShader(a: u32, b: u32),
    DetachShader(a: u32, b: u32),
    LinkProgram(a: u32),
    ValidateProgram(a: u32),
    ProgramValidationStatus(a: u32),
    ProgramStatus(a: u32),
    ProgramLog(a: u32),
    IsProgram(a: u32),
    UseProgram(a: u32),
    DeleteProgram(a: u32),
    AttribLocation(a: u32, b: String),
    BindAttrib(a: u32, b: u32, c: String),
    UniformLocation(a: u32, b: String),
    Uniform(a: i32, b: u32, c: Vec<f32>),
    Matrix(a: i32, b: u32, c: bool, d: Vec<f32>),
    UniformV(a: i32, b: u32, c: u32, d: Vec<f64>),
    MatrixV(a: i32, b: u8, c: u8, d: bool, e: Vec<f32>),
    CreateVertexArray,
    BindVertexArray(a: u32),
    DeleteVertexArray(a: u32),
    IsVertexArray(a: u32),
    CreateBuffer,
    BindBuffer(a: u32, b: u32),
    BufferData(a: u32, b: Vec<u8>),
    BufferSize(a: u32, b: usize),
    BufferSubData(a: u32, b: usize, c: Vec<u8>),
    DeleteBuffer(a: u32),
    AttribPointer(a: u32, b: u32, c: u32, d: bool, e: u32, f: usize),
    EnableAttrib(a: u32, b: bool),
    Attrib(a: u32, b: [f32; 4]),
    Viewport(a: i32, b: i32, c: u32, d: u32),
    Scissor(a: i32, b: i32, c: u32, d: u32),
    EnableScissor(a: bool),
    EnableDepth(a: bool),
    EnableBlend(a: bool),
    BlendFunc(a: u32, b: u32, c: u32, d: u32),
    BlendEquation(a: u32, b: u32),
    BlendColor(a: [f32; 4]),
    DepthMask(a: bool),
    DepthFunc(a: u32),
    FrontFace(a: u32),
    ColorMask(a: [bool; 4]),
    ClearColor(a: [f32; 4]),
    ClearDepth(a: f32),
    Clear(a: u32),
    AttribDivisor(a: u32, b: u32),
    DrawArraysInstanced(a: u32, b: u32, c: u32, d: u32),
    DrawElementsInstanced(a: u32, b: u32, c: u32, d: usize, e: u32),
    DrawArrays(a: u32, b: u32, c: u32),
    DrawElements(a: u32, b: u32, c: u32, d: usize),
    ReadPixels(a: i32, b: i32, c: u32, d: u32),
    ReadPixelsWide(a: i32, b: i32, c: u32, d: u32),
    ReadKind,
    BlitFramebuffer(a: [i32; 4], b: [i32; 4], c: u32, d: u32),
    ReadBuffer(a: u32),
    DrawBuffers(a: u32, b: [u32; 4]),
    DrawBufferAt(a: u32),
    FramebufferTextureLayer(a: u32, b: u32, c: u32, d: i32, e: i32),
    RenderbufferMultisample(a: u32, b: u32, c: u32, d: u32, e: u32),
    BufferSelection(a: bool),
    Width,
    Height,
    ReadWidth,
    ReadHeight,
    CreateFramebuffer,
    BindFramebuffer(a: u32, b: u32),
    DeleteFramebuffer(a: u32),
    CheckFramebuffer(a: u32),
    FramebufferTexture(a: u32, b: u32, c: u32, d: u32, e: i32),
    FramebufferRenderbuffer(a: u32, b: u32, c: u32, d: u32),
    FramebufferAttachment(a: u32, b: u32, c: u32),
    FramebufferBits(a: u32),
    CreateRenderbuffer,
    BindRenderbuffer(a: u32, b: u32),
    DeleteRenderbuffer(a: u32),
    RenderbufferStorage(a: u32, b: u32, c: u32, d: u32),
    RenderbufferParameter(a: u32, b: u32),
    ActiveAttribs(a: u32),
    ActiveUniforms(a: u32),
    GetUniform(a: u32, b: i32),
    UniformI(a: i32, b: Vec<i32>),
    CreateTexture,
    ActiveTexture(a: u32),
    BindTexture(a: u32, b: u32),
    DeleteTexture(a: u32),
    TexParameter(a: u32, b: u32, c: i32),
    GetTexParameter(a: u32, b: u32),
    TexImage(a: u32, b: i32, c: u32, d: u32, e: u32, f: i32, g: u32, h: u32, i: Option<Vec<u8>>),
    TexSubImage(a: u32, b: i32, c: i32, d: i32, e: u32, f: u32, g: u32, h: u32, i: Vec<u8>),
    /// target, level, internal, w, h, d, border, format, type, data, unpack
    TexImageX(a: u32, b: i32, c: u32, d: i32, e: i32, f: i32, g: i32, h: u32, i: u32, j: Option<Vec<u8>>, k: Unpack),
    /// target, level, x, y, z, w, h, d, format, type, data, unpack
    TexSubImageX(a: u32, b: i32, c: i32, d: i32, e: i32, f: i32, g: i32, h: i32, i: u32, j: u32, k: Vec<u8>, l: Unpack),
    /// target, level, internal, format, type, w, h, d, rgba, flip, premultiply
    TexImageDom(a: u32, b: i32, c: u32, d: u32, e: u32, f: u32, g: u32, h: u32, i: Vec<u8>, j: bool, k: bool),
    /// target, level, x, y, z, w, h, format, type, rgba, flip, premultiply
    TexSubImageDom(a: u32, b: i32, c: i32, d: i32, e: i32, f: u32, g: u32, h: u32, i: u32, j: u32, k: Vec<u8>, l: bool, m: bool),
    TexStorage(a: u32, b: i32, c: u32, d: i32, e: i32, f: i32),
    CopyTexImage(a: u32, b: i32, c: u32, d: i32, e: i32, f: i32, g: i32, h: i32),
    CopyTexSubImage(a: u32, b: i32, c: i32, d: i32, e: i32, f: i32, g: i32, h: i32, i: i32),
    GenerateMipmap(a: u32),
    EnableCull(a: bool),
    CullFace(a: u32),
    EnablePolygonOffset(a: bool),
    PolygonOffset(a: f64, b: f64),
    DepthRange(a: f64, b: f64),
    EnableStencil(a: bool),
    StencilState(a: [u32; 14]),
    ClearStencil(a: i32),
    FeedbackVaryings(a: u32, b: String, c: u32),
    FeedbackVarying(a: u32, b: u32),
    FeedbackVaryingCount(a: u32),
    CreateFeedback,
    DeleteFeedback(a: u32),
    BindFeedback(a: u32),
    BeginFeedback(a: u32),
    EndFeedback,
    PauseFeedback(a: bool),
    FeedbackPrimitives,
    RasterizerDiscard(a: bool),
    BindBufferRange(a: u32, b: u32, c: u32, d: f64, e: f64),
    IndexedParameter(a: u32, b: u32),
    UniformBlockCount(a: u32),
    UniformBlockIndex(a: u32, b: String),
    UniformBlockName(a: u32, b: u32),
    UniformBlockParameter(a: u32, b: u32, c: u32),
    UniformBlockBinding(a: u32, b: u32, c: u32),
    UniformIndices(a: u32, b: String),
    ActiveUniformsParameter(a: u32, b: Vec<f64>, c: u32),
    SamplesPassed,
    CreateSampler,
    DeleteSampler(a: u32),
    BindSampler(a: u32, b: u32),
    SamplerParameter(a: u32, b: u32, c: f64),
    GetSamplerParameter(a: u32, b: u32),
    EnableExtension(a: String),
    AttribIPointer(a: u32, b: u32, c: u32, d: u32, e: usize),
    AttribI(a: u32, b: [u32; 4], c: bool),
    FragDataLocation(a: u32, b: String),
    ClearBuffer(a: u32, b: i32, c: f64, d: [f64; 4], e: u8),
    CopyBufferSubData(a: u32, b: u32, c: f64, d: f64, e: f64),
    GetBufferSubData(a: u32, b: f64, c: f64),
    TexParameterF(a: u32, b: u32, c: f64),
}

/// The drawing buffer of a new context.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Init {
    pub width: u32,
    pub height: u32,
    /// The WebGL version, 1 or 2.
    pub version: u32,
    pub alpha: bool,
    pub depth: bool,
    pub stencil: bool,
}

/// What is asked of the context that draws. The answer is bytes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ask {
    /// The drawing buffer: RGBA8, the top row first.
    Frame,
    /// x, y, width, height and the kind of the read buffer (0 normalized,
    /// 1 float, 2 int, 3 uint): RGBA8 or four 32-bit values a pixel.
    Pixels(i32, i32, u32, u32, u32),
    /// target, offset, length
    Buffer(u32, u64, u64),
    /// A u64 that grows when samples pass.
    Samples,
    /// A u64 that grows with the primitives transform feedback writes.
    Primitives,
}

/// One entry of the stream to a context that draws what another one checked
/// ([`crate::Context::set_shadow`]). Every context has a number.
#[derive(Clone, Debug)]
pub enum Order {
    New(u32, Init),
    Drop(u32),
    /// A command, and the name it returned (0 if none).
    Run(u32, Command, u32),
    /// program, then name, first location and length of every uniform
    Uniforms(u32, u32, Vec<(String, i32, u32)>),
    /// program, block name, binding
    BlockBinding(u32, u32, String, u32),
    Resize(u32, u32, u32),
    /// The drawing buffer was presented and starts anew.
    Discard(u32),
    Ask(u32, Ask),
}

impl Wire for Init {
    fn put(&self, out: &mut Vec<u8>) {
        [self.width, self.height, self.version].put(out);
        [self.alpha, self.depth, self.stencil].put(out);
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        let [width, height, version] = <[u32; 3]>::take(from)?;
        let [alpha, depth, stencil] = <[bool; 3]>::take(from)?;
        Some(Init { width, height, version, alpha, depth, stencil })
    }
}
impl Wire for Ask {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Ask::Frame => 0u8.put(out),
            Ask::Pixels(x, y, w, h, kind) => {
                1u8.put(out);
                [*x, *y].put(out);
                [*w, *h, *kind].put(out);
            }
            Ask::Buffer(target, offset, len) => {
                2u8.put(out);
                target.put(out);
                [*offset, *len].put(out);
            }
            Ask::Samples => 3u8.put(out),
            Ask::Primitives => 4u8.put(out),
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match u8::take(from)? {
            0 => Ask::Frame,
            1 => Ask::Pixels(i32::take(from)?, i32::take(from)?, u32::take(from)?, u32::take(from)?, u32::take(from)?),
            2 => Ask::Buffer(u32::take(from)?, u64::take(from)?, u64::take(from)?),
            3 => Ask::Samples,
            4 => Ask::Primitives,
            _ => return None,
        })
    }
}
impl Wire for Order {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Order::New(id, init) => {
                0u8.put(out);
                id.put(out);
                init.put(out);
            }
            Order::Drop(id) => {
                1u8.put(out);
                id.put(out);
            }
            Order::Run(id, command, made) => {
                2u8.put(out);
                [*id, *made].put(out);
                command.put(out);
            }
            Order::Uniforms(id, program, all) => {
                3u8.put(out);
                [*id, *program, all.len() as u32].put(out);
                for (name, location, len) in all {
                    name.put(out);
                    location.put(out);
                    len.put(out);
                }
            }
            Order::BlockBinding(id, program, name, binding) => {
                4u8.put(out);
                [*id, *program, *binding].put(out);
                name.put(out);
            }
            Order::Resize(id, w, h) => {
                5u8.put(out);
                [*id, *w, *h].put(out);
            }
            Order::Discard(id) => {
                6u8.put(out);
                id.put(out);
            }
            Order::Ask(id, ask) => {
                7u8.put(out);
                id.put(out);
                ask.put(out);
            }
        }
    }
    fn take(from: &mut &[u8]) -> Option<Self> {
        Some(match u8::take(from)? {
            0 => Order::New(u32::take(from)?, Init::take(from)?),
            1 => Order::Drop(u32::take(from)?),
            2 => {
                let [id, made] = <[u32; 2]>::take(from)?;
                Order::Run(id, Command::take(from)?, made)
            }
            3 => {
                let [id, program, n] = <[u32; 3]>::take(from)?;
                let all = (0..n).map(|_| Some((String::take(from)?, i32::take(from)?, u32::take(from)?))).collect::<Option<_>>()?;
                Order::Uniforms(id, program, all)
            }
            4 => {
                let [id, program, binding] = <[u32; 3]>::take(from)?;
                Order::BlockBinding(id, program, String::take(from)?, binding)
            }
            5 => {
                let [id, w, h] = <[u32; 3]>::take(from)?;
                Order::Resize(id, w, h)
            }
            6 => Order::Discard(u32::take(from)?),
            7 => Order::Ask(u32::take(from)?, Ask::take(from)?),
            _ => return None,
        })
    }
}

impl Command {
    pub fn draws(&self) -> bool {
        matches!(
            self,
            Self::Clear(_)
                | Self::ClearBuffer(..)
                | Self::BlitFramebuffer(..)
                | Self::DrawArrays(..)
                | Self::DrawElements(..)
                | Self::DrawArraysInstanced(..)
                | Self::DrawElementsInstanced(..)
        )
    }

    /// Commands that neither read nor replace what waiting draws use: the
    /// images, textures and sampler objects. (Draws have taken their vertices,
    /// uniforms and state along.)
    pub fn leaves_draws_waiting(&self) -> bool {
        matches!(
            self,
            Self::UseProgram(_)
                | Self::AttribLocation(..)
                | Self::UniformLocation(..)
                | Self::Uniform(..)
                | Self::UniformI(..)
                | Self::UniformV(..)
                | Self::Matrix(..)
                | Self::MatrixV(..)
                | Self::CreateVertexArray
                | Self::BindVertexArray(_)
                | Self::DeleteVertexArray(_)
                | Self::IsVertexArray(_)
                | Self::CreateBuffer
                | Self::BindBuffer(..)
                | Self::BufferData(..)
                | Self::BufferSize(..)
                | Self::BufferSubData(..)
                | Self::DeleteBuffer(_)
                | Self::BindBufferRange(..)
                | Self::AttribPointer(..)
                | Self::AttribIPointer(..)
                | Self::AttribDivisor(..)
                | Self::EnableAttrib(..)
                | Self::Attrib(..)
                | Self::AttribI(..)
                | Self::Viewport(..)
                | Self::Scissor(..)
                | Self::EnableScissor(_)
                | Self::EnableDepth(_)
                | Self::EnableBlend(_)
                | Self::EnableStencil(_)
                | Self::EnableCull(_)
                | Self::EnablePolygonOffset(_)
                | Self::BlendFunc(..)
                | Self::BlendEquation(..)
                | Self::BlendColor(_)
                | Self::DepthMask(_)
                | Self::DepthFunc(_)
                | Self::DepthRange(..)
                | Self::FrontFace(_)
                | Self::CullFace(_)
                | Self::PolygonOffset(..)
                | Self::ColorMask(_)
                | Self::StencilState(_)
                | Self::ClearColor(_)
                | Self::ClearDepth(_)
                | Self::ClearStencil(_)
                | Self::ActiveTexture(_)
                | Self::BindTexture(..)
                | Self::BindSampler(..)
                | Self::Width
                | Self::Height
                | Self::DrawArrays(..)
                | Self::DrawElements(..)
                | Self::DrawArraysInstanced(..)
                | Self::DrawElementsInstanced(..)
        )
    }

    /// Commands that only ask something.
    pub fn asks(&self) -> bool {
        matches!(
            self,
                Self::ShaderStatus(..)
                | Self::ShaderLog(..)
                | Self::IsShader(..)
                | Self::GetShaderSource(..)
                | Self::ValidateProgram(..)
                | Self::ProgramValidationStatus(..)
                | Self::ProgramStatus(..)
                | Self::ProgramLog(..)
                | Self::IsProgram(..)
                | Self::AttribLocation(..)
                | Self::UniformLocation(..)
                | Self::IsVertexArray(..)
                | Self::ReadPixels(..)
                | Self::ReadPixelsWide(..)
                | Self::ReadKind
                | Self::DrawBufferAt(..)
                | Self::BufferSelection(..)
                | Self::Width
                | Self::Height
                | Self::ReadWidth
                | Self::ReadHeight
                | Self::CheckFramebuffer(..)
                | Self::FramebufferAttachment(..)
                | Self::FramebufferBits(..)
                | Self::RenderbufferParameter(..)
                | Self::ActiveAttribs(..)
                | Self::ActiveUniforms(..)
                | Self::GetUniform(..)
                | Self::GetTexParameter(..)
                | Self::FeedbackVarying(..)
                | Self::FeedbackVaryingCount(..)
                | Self::FeedbackPrimitives
                | Self::IndexedParameter(..)
                | Self::UniformBlockCount(..)
                | Self::UniformBlockIndex(..)
                | Self::UniformBlockName(..)
                | Self::UniformBlockParameter(..)
                | Self::UniformIndices(..)
                | Self::ActiveUniformsParameter(..)
                | Self::SamplesPassed
                | Self::GetSamplerParameter(..)
                | Self::FragDataLocation(..)
                | Self::GetBufferSubData(..)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_survive_the_wire() {
        let unpack = Unpack { alignment: 2, row_length: 7, flip_y: true, ..Unpack::default() };
        let sent = [
            Command::CreateProgram,
            Command::ShaderSource(3, "void main() {}".into()),
            Command::Matrix(-1, 4, false, vec![1.5; 16]),
            Command::UniformV(2, 3, 4, vec![0.25, -8.0]),
            Command::ColorMask([true, false, true, false]),
            Command::BufferSubData(5, 1 << 33, vec![1, 2, 3]),
            Command::TexImageX(1, 2, 3, 4, 5, 6, 0, 7, 8, Some(vec![9; 5]), unpack),
            Command::TexImageX(1, 2, 3, 4, 5, 6, 0, 7, 8, None, unpack),
        ];
        let mut stream = Vec::new();
        for command in &sent {
            command.put(&mut stream);
        }
        let mut from = &stream[..];
        for command in &sent {
            assert_eq!(format!("{:?}", Command::take(&mut from).unwrap()), format!("{command:?}"));
        }
        assert!(from.is_empty());
        for end in 0..stream.len() {
            // Whatever is cut off is refused, never read past.
            let mut from = &stream[..end];
            while Command::take(&mut from).is_some() {}
        }
        let init = Init { width: 3, height: 4, version: 2, alpha: true, depth: false, stencil: true };
        for order in [
            Order::New(1, init),
            Order::Drop(1),
            Order::Run(2, Command::CreateBuffer, 7),
            Order::Uniforms(2, 3, vec![("u".into(), 4, 1), ("v".into(), 5, 8)]),
            Order::BlockBinding(2, 3, "B".into(), 1),
            Order::Resize(2, 8, 9),
            Order::Discard(2),
            Order::Ask(2, Ask::Frame),
            Order::Ask(2, Ask::Pixels(-1, 2, 3, 4, 1)),
            Order::Ask(2, Ask::Buffer(1, 2, 3)),
            Order::Ask(2, Ask::Samples),
        ] {
            let mut stream = Vec::new();
            order.put(&mut stream);
            assert_eq!(format!("{:?}", Order::take(&mut &stream[..]).unwrap()), format!("{order:?}"));
            assert!(Order::take(&mut &stream[..stream.len() - 1]).is_none());
        }
        let mut huge = Vec::new();
        Command::BufferData(0, Vec::new()).put(&mut huge);
        let at = huge.len() - 4;
        huge[at..].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Command::take(&mut &huge[..]).is_none());
        assert!(Command::take(&mut &[0xff, 0xff][..]).is_none());
    }
}
