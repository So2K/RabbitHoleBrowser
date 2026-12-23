//! Experimental WebGL bridge to our own software GL implementation.
//!
//! JavaScript owns WebIDL conversion, object brands and the GL error flags.
//! The host owns the real contexts and copies their drawing buffers into the
//! same RGBA surfaces that Canvas2D presents to the engine.

use crate::canvas2d::{self, Surface};
use crate::host::{arg, arg_str, object_from};
use rabbithole_js::{JsResult, ObjectId, Realm, Value};
use rabbithole_webgl::{Ask, Command, Context, Init, Order, Recording, Reply};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

const INVALID_OPERATION: u32 = 0x0502;
const CONTEXT_LOST: u32 = 0x9242;
// Limit a single upload before copying JS-owned bytes. The backend also
// enforces its own aggregate resource budget across all buffer objects.
const MAX_UPLOAD_BYTES: usize = 64 * 1024 * 1024;

/// Orders that wait in the page's process for the next question.
const MAX_WAITING: usize = 256 * 1024;

/// Draws contexts with the graphics card, in another process. Orders are
/// [`rabbithole_webgl::Order`]s one after another, of any context.
pub trait GlDrawer: Send + Sync {
    /// Must not wait for the orders to run.
    fn send(&self, orders: Vec<u8>);
    /// Sends orders that end with a question. `None`: every context is lost.
    fn ask(&self, orders: Vec<u8>) -> Option<Vec<u8>>;
}

type OpenDrawer = Box<dyn Fn() -> Option<Arc<dyn GlDrawer>> + Send + Sync>;
static DRAWER: OnceLock<OpenDrawer> = OnceLock::new();

/// How new contexts of this process find their drawer. `None` from `open`
/// (or no call of this) leaves them to the software renderer.
pub fn set_gl_drawer(open: OpenDrawer) {
    let _ = DRAWER.set(open);
}

/// A context's drawing side. The [`Context`] here is its shadow then.
struct Remote {
    drawer: Arc<dyn GlDrawer>,
    id: u32,
    orders: Recording,
    lost: bool,
}

impl Remote {
    fn open(init: Init) -> Option<Remote> {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let drawer = DRAWER.get()?()?;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut orders = Recording::new(id);
        orders.write(&Order::New(id, init));
        let mut new = Remote { drawer, id, orders, lost: false };
        // (A context that cannot be made must not be found out later.)
        new.ask(Ask::Pixels(0, 0, 1, 1, 0)).filter(|pixel| pixel.len() == 4).map(|_| new)
    }

    fn ask(&mut self, ask: Ask) -> Option<Vec<u8>> {
        if self.lost {
            return None;
        }
        self.orders.write(&Order::Ask(self.id, ask));
        let answer = self.drawer.ask(self.orders.take());
        self.lost = answer.is_none();
        answer
    }

    fn counter(&mut self, ask: Ask) -> Result<Reply, u32> {
        let answer = self.ask(ask).ok_or(CONTEXT_LOST)?;
        Ok(Reply::Number(answer.try_into().map(u64::from_le_bytes).unwrap_or(0) as f64))
    }

    fn run(&mut self, shadow: &mut Context, command: Command) -> GlResult {
        if self.lost {
            return Err(CONTEXT_LOST);
        }
        let question = match &command {
            Command::ReadPixels(x, y, w, h) => Some(Ask::Pixels(*x, *y, *w, *h, 0)),
            Command::ReadPixelsWide(x, y, w, h) => Some(Ask::Pixels(*x, *y, *w, *h, shadow.read_buffer_kind_code())),
            Command::GetBufferSubData(target, offset, len) => Some(Ask::Buffer(*target, *offset as u64, *len as u64)),
            Command::SamplesPassed => return self.counter(Ask::Samples),
            Command::FeedbackPrimitives => return self.counter(Ask::Primitives),
            _ => None,
        };
        let entry = self.orders.begin(&command);
        let result = shadow.execute(command);
        if let Some(entry) = entry {
            self.orders.end(entry, shadow, &result);
        }
        let reply = result.map_err(|e| e.code())?;
        if let Some(question) = question {
            return self.ask(question).map(Reply::Bytes).ok_or(CONTEXT_LOST);
        }
        if self.orders.len() > MAX_WAITING {
            self.drawer.send(self.orders.take());
        }
        Ok(reply)
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.orders.write(&Order::Drop(self.id));
        self.drawer.send(self.orders.take());
    }
}

#[derive(Default)]
pub(crate) struct WebGlStore {
    pub(crate) contexts: HashMap<u32, DrawingContext>,
}

pub(crate) struct DrawingContext {
    ctx: Context,
    remote: Option<Remote>,
    alpha: bool,
    premultiplied: bool,
    /// Drawn into since the surface got its pixels.
    dirty: bool,
}

/// Brings the surface of canvas `id` up to date with its WebGL drawing buffer.
pub(crate) fn sync_surface(store: &mut canvas2d::CanvasStore, id: u32) {
    if let (Some(record), Some(surface)) = (store.webgl.contexts.get_mut(&id).filter(|r| r.dirty), store.surfaces.get_mut(&id)) {
        record.sync(surface);
    }
}

impl DrawingContext {
    fn sync(&mut self, surface: &mut Surface) {
        self.dirty = false;
        let (w, h) = self.ctx.dimensions();
        if let Some(remote) = &mut self.remote {
            match remote.ask(Ask::Frame) {
                Some(frame) if frame.len() == w as usize * h as usize * 4 => surface.rgba = frame,
                // The last picture stays until the page hears of the loss.
                _ => {
                    remote.lost = true;
                    return;
                }
            }
        } else {
            self.ctx.flush();
            surface.rgba.clear();
            surface.rgba.extend_from_slice(self.ctx.framebuffer_rgba());
        }
        surface.width = w;
        surface.height = h;
        for pixel in surface.rgba.chunks_exact_mut(4) {
            if !self.alpha {
                pixel[3] = 255;
            } else if self.premultiplied {
                // The GL buffer is interpreted as premultiplied by the page
                // compositor; Canvas2D's source surfaces use straight RGBA.
                let a = pixel[3] as u32;
                if a == 255 {
                    continue;
                }
                for channel in &mut pixel[..3] {
                    *channel = if a == 0 {
                        0
                    } else {
                        ((*channel as u32 * 255 + a / 2) / a).min(255) as u8
                    };
                }
            }
        }
    }
}

type GlResult = Result<Reply, u32>;

fn response(realm: &mut Realm, result: GlResult) -> Value {
    let (error, value) = match result {
        Ok(Reply::Void) => (0, Value::Undefined),
        Ok(Reply::Number(n)) => (0, Value::Number(n)),
        Ok(Reply::Bool(b)) => (0, Value::Bool(b)),
        Ok(Reply::Text(s)) => (0, Value::str(&s)),
        Ok(Reply::Bytes(b)) => (0, crate::fetch::make_array_buffer(realm, b)),
        Ok(Reply::Doubles(values)) => (
            0,
            crate::fetch::make_array_buffer(realm, values.iter().flat_map(|v| v.to_le_bytes()).collect()),
        ),
        Ok(Reply::Values(values)) => (
            0,
            crate::fetch::make_array_buffer(
                realm,
                values.iter().flat_map(|v| v.to_le_bytes()).collect(),
            ),
        ),
        Ok(Reply::Infos(infos)) => {
            let values = infos
                .into_iter()
                .map(|info| {
                    object_from(
                        realm,
                        vec![
                            ("name", Value::str(&info.name)),
                            ("size", Value::Number(info.size as f64)),
                            ("type", Value::Number(info.kind as f64)),
                        ],
                    )
                })
                .collect();
            (0, realm.new_array_value(values))
        }
        Err(e) => (e, Value::Null),
    };
    object_from(
        realm,
        vec![("error", Value::Number(error as f64)), ("value", value)],
    )
}

fn number(realm: &mut Realm, args: &[Value], i: usize) -> JsResult<f64> {
    realm.to_number(arg(args, i))
}

fn byte_source(realm: &mut Realm, value: &Value) -> JsResult<Vec<u8>> {
    let Some(id) = value.as_object() else {
        return Err(realm.throw_type_error("WebGL: expected an ArrayBuffer or ArrayBufferView"));
    };
    let length = match &realm.obj(id).kind {
        rabbithole_js::ObjectKind::ArrayBuffer(buffer) => buffer.bytes.borrow().len(),
        rabbithole_js::ObjectKind::TypedArray(view) => {
            rabbithole_js::builtins::typed_array::typed_array_length(realm, view)
                .saturating_mul(view.kind.element_size())
        }
        _ => return Err(realm.throw_type_error("WebGL: expected an ArrayBuffer or typed array")),
    };
    if length > MAX_UPLOAD_BYTES {
        return Err(realm.throw_range_error("WebGL upload exceeds the renderer's memory limit"));
    }
    Ok(crate::fetch::body_bytes_from_value(realm, value)?.0)
}

fn limits(realm: &mut Realm, _: Value, _: &[Value]) -> JsResult<Value> {
    Ok(object_from(
        realm,
        vec![
            ("maxUploadBytes", Value::Number(MAX_UPLOAD_BYTES as f64)),
            (
                "maxDimension",
                Value::Number(rabbithole_webgl::MAX_DIMENSION as f64),
            ),
            (
                "maxPixels",
                Value::Number(rabbithole_webgl::MAX_PIXELS as f64),
            ),
            (
                "maxVertexAttribs",
                Value::Number(rabbithole_webgl::MAX_VERTEX_ATTRIBS as f64),
            ),
            (
                "maxTextureUnits",
                Value::Number(rabbithole_webgl::MAX_TEXTURE_UNITS as f64),
            ),
        ],
    ))
}

fn create(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let id = number(realm, args, 0)? as u32;
    let w = (number(realm, args, 1)? as u32).max(1);
    let h = (number(realm, args, 2)? as u32).max(1);
    let alpha = realm.to_boolean(&arg(args, 3));
    let premultiplied = realm.to_boolean(&arg(args, 4));
    let version = number(realm, args, 5)? as u32;
    let depth = realm.to_boolean(&arg(args, 6));
    let stencil = realm.to_boolean(&arg(args, 7));
    let result = match version {
        1 => Context::new(w, h),
        2 => Context::new_webgl2(w, h),
        _ => Err(rabbithole_webgl::Error::InvalidValue),
    }
    .map_err(|e| e.code())
    .and_then(|mut ctx| {
        ctx.set_alpha_channel(alpha);
        ctx.set_depth_channel(depth);
        ctx.set_stencil_channel(stencil);
        canvas2d::store(|store| {
            if !store.surfaces.contains_key(&id) || store.webgl.contexts.contains_key(&id) {
                return Err(INVALID_OPERATION);
            }
            let remote = Remote::open(Init { width: w, height: h, version, alpha, depth, stencil });
            if remote.is_some() {
                ctx.set_shadow(true);
            } else {
                ctx.set_deferred(true);
            }
            let mut context = DrawingContext {
                ctx,
                remote,
                alpha,
                premultiplied,
                dirty: false,
            };
            context.sync(store.surfaces.get_mut(&id).expect("checked canvas"));
            store.webgl.contexts.insert(id, context);
            Ok(Reply::Void)
        })
    });
    Ok(response(realm, result))
}

pub(crate) fn resize_surface(id: u32, w: u32, h: u32) -> Result<(), u32> {
    canvas2d::store(|store| {
        let record = store.webgl.contexts.get_mut(&id).ok_or(INVALID_OPERATION)?;
        record.ctx.flush();
        record
            .ctx
            .resize(w.max(1), h.max(1))
            .map_err(|e| e.code())?;
        if let Some(remote) = &mut record.remote {
            let (w, h) = record.ctx.dimensions();
            remote.orders.write(&Order::Resize(remote.id, w, h));
        }
        if let Some(surface) = store.surfaces.get_mut(&id) {
            record.sync(surface);
        }
        Ok(())
    })
}

fn resize(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let id = number(realm, args, 0)? as u32;
    let w = number(realm, args, 1)? as u32;
    let h = number(realm, args, 2)? as u32;
    Ok(response(
        realm,
        resize_surface(id, w, h).map(|_| Reply::Void),
    ))
}

fn lose(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let id = number(realm, args, 0)? as u32;
    canvas2d::store(|store| {
        store.webgl.contexts.remove(&id);
        if let Some(surface) = store.surfaces.get_mut(&id) {
            surface.width = 0;
            surface.height = 0;
            surface.rgba.clear();
        }
    });
    Ok(Value::Undefined)
}

fn discard(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let id = number(realm, args, 0)? as u32;
    let result = canvas2d::store(|store| {
        let record = store.webgl.contexts.get_mut(&id).ok_or(INVALID_OPERATION)?;
        if record.dirty {
            if let Some(surface) = store.surfaces.get_mut(&id) {
                record.sync(surface);
            }
        }
        if let Some(remote) = &mut record.remote {
            remote.orders.write(&Order::Discard(remote.id));
            return Ok(Reply::Void);
        }
        let (w, h) = record.ctx.dimensions();
        // Discard the GL drawing buffer after presentation. The Surface is
        // deliberately retained: it is the image already handed to the page.
        record.ctx.resize(w, h).map_err(|e| e.code())?;
        Ok(Reply::Void)
    });
    Ok(response(realm, result))
}

// Parse every argument before borrowing host state: ToNumber/ToString may
// execute arbitrary page JavaScript, including more canvas commands.
fn parse(realm: &mut Realm, op: &str, args: &[Value]) -> JsResult<Option<Command>> {
    macro_rules! n {
        ($i:expr) => {
            number(realm, args, $i)?
        };
    }
    macro_rules! u {
        ($i:expr) => {
            n!($i) as u32
        };
    }
    macro_rules! b {
        ($i:expr) => {
            realm.to_boolean(&arg(args, $i))
        };
    }
    let floats = |realm: &mut Realm, i| -> JsResult<Vec<f32>> {
        let bytes = byte_source(realm, &arg(args, i))?;
        Ok(bytes
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
            .collect())
    };
    Ok(Some(match op {
        "createShader" => Command::CreateShader(u!(2)),
        "shaderSource" => Command::ShaderSource(u!(2), arg_str(realm, args, 3)?),
        "compileShader" => Command::CompileShader(u!(2)),
        "shaderStatus" => Command::ShaderStatus(u!(2)),
        "shaderLog" => Command::ShaderLog(u!(2)),
        "isShader" => Command::IsShader(u!(2)),
        "getShaderSource" => Command::GetShaderSource(u!(2)),
        "deleteShader" => Command::DeleteShader(u!(2)),
        "createProgram" => Command::CreateProgram,
        "attachShader" => Command::AttachShader(u!(2), u!(3)),
        "detachShader" => Command::DetachShader(u!(2), u!(3)),
        "linkProgram" => Command::LinkProgram(u!(2)),
        "validateProgram" => Command::ValidateProgram(u!(2)),
        "programValidationStatus" => Command::ProgramValidationStatus(u!(2)),
        "programStatus" => Command::ProgramStatus(u!(2)),
        "programLog" => Command::ProgramLog(u!(2)),
        "isProgram" => Command::IsProgram(u!(2)),
        "useProgram" => Command::UseProgram(u!(2)),
        "deleteProgram" => Command::DeleteProgram(u!(2)),
        "attribLocation" => Command::AttribLocation(u!(2), arg_str(realm, args, 3)?),
        "bindAttrib" => Command::BindAttrib(u!(2), u!(3), arg_str(realm, args, 4)?),
        "uniformLocation" => Command::UniformLocation(u!(2), arg_str(realm, args, 3)?),
        "uniform" => Command::Uniform(n!(2) as i32, u!(3), floats(realm, 4)?),
        "uniformv" => Command::UniformV(
            n!(2) as i32,
            u!(3),
            u!(4),
            byte_source(realm, &arg(args, 5))?.chunks_exact(8).map(|v| f64::from_le_bytes(v.try_into().unwrap())).collect(),
        ),
        "matrixv" => Command::MatrixV(n!(2) as i32, u!(3) as u8, u!(4) as u8, b!(5), floats(realm, 6)?),
        "matrix2" => Command::Matrix(n!(2) as i32, 2, b!(3), floats(realm, 4)?),
        "matrix3" => Command::Matrix(n!(2) as i32, 3, b!(3), floats(realm, 4)?),
        "matrix4" => Command::Matrix(n!(2) as i32, 4, b!(3), floats(realm, 4)?),
        "createVertexArray" => Command::CreateVertexArray,
        "bindVertexArray" => Command::BindVertexArray(u!(2)),
        "deleteVertexArray" => Command::DeleteVertexArray(u!(2)),
        "isVertexArray" => Command::IsVertexArray(u!(2)),
        "createBuffer" => Command::CreateBuffer,
        "bindBuffer" => Command::BindBuffer(u!(2), u!(3)),
        "bufferData" => Command::BufferData(u!(2), byte_source(realm, &arg(args, 3))?),
        "bufferSize" => Command::BufferSize(u!(2), n!(3) as usize),
        "bufferSubData" => {
            Command::BufferSubData(u!(2), n!(3) as usize, byte_source(realm, &arg(args, 4))?)
        }
        "deleteBuffer" => Command::DeleteBuffer(u!(2)),
        "attribPointer" => {
            Command::AttribPointer(u!(2), u!(3), u!(4), b!(5), u!(6), n!(7) as usize)
        }
        "enableAttrib" => Command::EnableAttrib(u!(2), b!(3)),
        "attribIPointer" => Command::AttribIPointer(u!(2), u!(3), u!(4), u!(5), n!(6) as usize),
        "attribI" => Command::AttribI(u!(2), [n!(3) as i64 as u32, n!(4) as i64 as u32, n!(5) as i64 as u32, n!(6) as i64 as u32], b!(7)),
        "attrib" => Command::Attrib(
            u!(2),
            [n!(3) as f32, n!(4) as f32, n!(5) as f32, n!(6) as f32],
        ),
        "viewport" => Command::Viewport(n!(2) as i32, n!(3) as i32, u!(4), u!(5)),
        "scissor" => Command::Scissor(n!(2) as i32, n!(3) as i32, u!(4), u!(5)),
        "enableScissor" => Command::EnableScissor(b!(2)),
        "enableDepth" => Command::EnableDepth(b!(2)),
        "enableBlend" => Command::EnableBlend(b!(2)),
        "blendFunc" => Command::BlendFunc(u!(2), u!(3), u!(4), u!(5)),
        "blendEquation" => Command::BlendEquation(u!(2), u!(3)),
        "blendColor" => {
            Command::BlendColor([n!(2) as f32, n!(3) as f32, n!(4) as f32, n!(5) as f32])
        }
        "depthMask" => Command::DepthMask(b!(2)),
        "depthFunc" => Command::DepthFunc(u!(2)),
        "frontFace" => Command::FrontFace(u!(2)),
        "colorMask" => Command::ColorMask([b!(2), b!(3), b!(4), b!(5)]),
        "clearColor" => {
            Command::ClearColor([n!(2) as f32, n!(3) as f32, n!(4) as f32, n!(5) as f32])
        }
        "clearDepth" => Command::ClearDepth(n!(2) as f32),
        "clear" => Command::Clear(u!(2)),
        "attribDivisor" => Command::AttribDivisor(u!(2), u!(3)),
        "drawArraysInstanced" => Command::DrawArraysInstanced(u!(2), u!(3), u!(4), u!(5)),
        "drawElementsInstanced" => {
            Command::DrawElementsInstanced(u!(2), u!(3), u!(4), n!(5) as usize, u!(6))
        }
        "drawArrays" => Command::DrawArrays(u!(2), u!(3), u!(4)),
        "drawElements" => Command::DrawElements(u!(2), u!(3), u!(4), n!(5) as usize),
        "readPixels" => Command::ReadPixels(n!(2) as i32, n!(3) as i32, u!(4), u!(5)),
        "readPixelsWide" => Command::ReadPixelsWide(n!(2) as i32, n!(3) as i32, u!(4), u!(5)),
        "readKind" => Command::ReadKind,
        "blitFramebuffer" => Command::BlitFramebuffer(
            [n!(2) as i32, n!(3) as i32, n!(4) as i32, n!(5) as i32],
            [n!(6) as i32, n!(7) as i32, n!(8) as i32, n!(9) as i32], u!(10), u!(11)),
        "readBuffer" => Command::ReadBuffer(u!(2)),
        "drawBuffers" => Command::DrawBuffers(u!(2), [u!(3), u!(4), u!(5), u!(6)]),
        "drawBufferAt" => Command::DrawBufferAt(u!(2)),
        "framebufferTextureLayer" => Command::FramebufferTextureLayer(u!(2), u!(3), u!(4), n!(5) as i32, n!(6) as i32),
        "renderbufferMultisample" => Command::RenderbufferMultisample(u!(2), u!(3), u!(4), u!(5), u!(6)),
        "bufferSelection" => Command::BufferSelection(b!(2)),
        "width" => Command::Width,
        "height" => Command::Height,
        "readWidth" => Command::ReadWidth,
        "readHeight" => Command::ReadHeight,
        "createFramebuffer" => Command::CreateFramebuffer,
        "bindFramebuffer" => Command::BindFramebuffer(u!(2), u!(3)),
        "deleteFramebuffer" => Command::DeleteFramebuffer(u!(2)),
        "checkFramebuffer" => Command::CheckFramebuffer(u!(2)),
        "framebufferTexture" => {
            Command::FramebufferTexture(u!(2), u!(3), u!(4), u!(5), n!(6) as i32)
        }
        "framebufferRenderbuffer" => Command::FramebufferRenderbuffer(u!(2), u!(3), u!(4), u!(5)),
        "framebufferAttachment" => Command::FramebufferAttachment(u!(2), u!(3), u!(4)),
        "framebufferBits" => Command::FramebufferBits(u!(2)),
        "createRenderbuffer" => Command::CreateRenderbuffer,
        "bindRenderbuffer" => Command::BindRenderbuffer(u!(2), u!(3)),
        "deleteRenderbuffer" => Command::DeleteRenderbuffer(u!(2)),
        "renderbufferStorage" => Command::RenderbufferStorage(u!(2), u!(3), u!(4), u!(5)),
        "renderbufferParameter" => Command::RenderbufferParameter(u!(2), u!(3)),
        "activeAttribs" => Command::ActiveAttribs(u!(2)),
        "activeUniforms" => Command::ActiveUniforms(u!(2)),
        "getUniform" => Command::GetUniform(u!(2), n!(3) as i32),
        "uniformI" => Command::UniformI(
            n!(2) as i32,
            byte_source(realm, &arg(args, 3))?
                .chunks_exact(4)
                .map(|v| i32::from_le_bytes(v.try_into().unwrap()))
                .collect(),
        ),
        "createTexture" => Command::CreateTexture,
        "activeTexture" => Command::ActiveTexture(u!(2)),
        "bindTexture" => Command::BindTexture(u!(2), u!(3)),
        "deleteTexture" => Command::DeleteTexture(u!(2)),
        "texParameter" => Command::TexParameter(u!(2), u!(3), n!(4) as i32),
        "texParameterF" => Command::TexParameterF(u!(2), u!(3), n!(4)),
        "generateMipmap" => Command::GenerateMipmap(u!(2)),
        "enableCull" => Command::EnableCull(b!(2)),
        "cullFace" => Command::CullFace(u!(2)),
        "enablePolygonOffset" => Command::EnablePolygonOffset(b!(2)),
        "polygonOffset" => Command::PolygonOffset(n!(2), n!(3)),
        "depthRange" => Command::DepthRange(n!(2), n!(3)),
        "enableStencil" => Command::EnableStencil(b!(2)),
        "stencilState" => Command::StencilState([u!(2), n!(3) as i32 as u32, u!(4), u!(5), u!(6), u!(7), u!(8), u!(9), n!(10) as i32 as u32, u!(11), u!(12), u!(13), u!(14), u!(15)]),
        "clearStencil" => Command::ClearStencil(n!(2) as i32),
        "feedbackVaryings" => Command::FeedbackVaryings(u!(2), arg_str(realm, args, 3)?, u!(4)),
        "feedbackVarying" => Command::FeedbackVarying(u!(2), u!(3)),
        "feedbackVaryingCount" => Command::FeedbackVaryingCount(u!(2)),
        "createFeedback" => Command::CreateFeedback,
        "deleteFeedback" => Command::DeleteFeedback(u!(2)),
        "bindFeedback" => Command::BindFeedback(u!(2)),
        "beginFeedback" => Command::BeginFeedback(u!(2)),
        "endFeedback" => Command::EndFeedback,
        "pauseFeedback" => Command::PauseFeedback(b!(2)),
        "feedbackPrimitives" => Command::FeedbackPrimitives,
        "rasterizerDiscard" => Command::RasterizerDiscard(b!(2)),
        "bindBufferRange" => Command::BindBufferRange(u!(2), u!(3), u!(4), n!(5), n!(6)),
        "indexedParameter" => Command::IndexedParameter(u!(2), u!(3)),
        "uniformBlockCount" => Command::UniformBlockCount(u!(2)),
        "uniformBlockIndex" => Command::UniformBlockIndex(u!(2), arg_str(realm, args, 3)?),
        "uniformBlockName" => Command::UniformBlockName(u!(2), u!(3)),
        "uniformBlockParameter" => Command::UniformBlockParameter(u!(2), u!(3), u!(4)),
        "uniformBlockBinding" => Command::UniformBlockBinding(u!(2), u!(3), u!(4)),
        "uniformIndices" => Command::UniformIndices(u!(2), arg_str(realm, args, 3)?),
        "activeUniformsParameter" => Command::ActiveUniformsParameter(u!(2), byte_source(realm, &arg(args, 3))?.chunks_exact(8).map(|v| f64::from_le_bytes(v.try_into().unwrap())).collect(), u!(4)),
        "samplesPassed" => Command::SamplesPassed,
        "createSampler" => Command::CreateSampler,
        "deleteSampler" => Command::DeleteSampler(u!(2)),
        "bindSampler" => Command::BindSampler(u!(2), u!(3)),
        "samplerParameter" => Command::SamplerParameter(u!(2), u!(3), n!(4)),
        "getSamplerParameter" => Command::GetSamplerParameter(u!(2), u!(3)),
        "enableExtension" => Command::EnableExtension(arg_str(realm, args, 2)?),
        "fragDataLocation" => Command::FragDataLocation(u!(2), arg_str(realm, args, 3)?),
        "clearBuffer" => Command::ClearBuffer(u!(2), n!(3) as i32, n!(4), [n!(5), n!(6), n!(7), n!(8)], n!(9) as u8),
        "copyBufferSubData" => Command::CopyBufferSubData(u!(2), u!(3), n!(4), n!(5), n!(6)),
        "getBufferSubData" => Command::GetBufferSubData(u!(2), n!(3), n!(4)),
        "texStorage" => Command::TexStorage(u!(2), n!(3) as i32, u!(4), n!(5) as i32, n!(6) as i32, n!(7) as i32),
        "copyTexImage" => Command::CopyTexImage(u!(2), n!(3) as i32, u!(4), n!(5) as i32, n!(6) as i32, n!(7) as i32, n!(8) as i32, n!(9) as i32),
        "copyTexSubImage" => Command::CopyTexSubImage(u!(2), n!(3) as i32, n!(4) as i32, n!(5) as i32, n!(6) as i32, n!(7) as i32, n!(8) as i32, n!(9) as i32, n!(10) as i32),
        "texImageX" => {
            let unpack = unpack_args(realm, args, 12)?;
            Command::TexImageX(u!(2), n!(3) as i32, u!(4), n!(5) as i32, n!(6) as i32, n!(7) as i32, n!(8) as i32, u!(9), u!(10),
                if arg(args, 11).is_nullish() { None } else { Some(byte_source(realm, &arg(args, 11))?) }, unpack)
        }
        "texSubImageX" | "texSubImage3" => {
            let unpack = unpack_args(realm, args, 13)?;
            Command::TexSubImageX(u!(2), n!(3) as i32, n!(4) as i32, n!(5) as i32, n!(6) as i32, n!(7) as i32, n!(8) as i32, n!(9) as i32, u!(10), u!(11), byte_source(realm, &arg(args, 12))?, unpack)
        }
        "texImageDom" => Command::TexImageDom(u!(2), n!(3) as i32, u!(4), u!(5), u!(6), u!(7), u!(8), u!(9), byte_source(realm, &arg(args, 10))?, b!(11), b!(12)),
        "texSubImageDom" => Command::TexSubImageDom(u!(2), n!(3) as i32, n!(4) as i32, n!(5) as i32, n!(6) as i32, u!(7), u!(8), u!(9), u!(10), u!(11), byte_source(realm, &arg(args, 12))?, b!(13), b!(14)),
        "getTexParameter" => Command::GetTexParameter(u!(2), u!(3)),
        "texImage" => Command::TexImage(
            u!(2),
            n!(3) as i32,
            u!(4),
            u!(5),
            u!(6),
            n!(7) as i32,
            u!(8),
            u!(9),
            if arg(args, 10).is_nullish() {
                None
            } else {
                Some(byte_source(realm, &arg(args, 10))?)
            },
        ),
        "texSubImage" => Command::TexSubImage(
            u!(2),
            n!(3) as i32,
            n!(4) as i32,
            n!(5) as i32,
            u!(6),
            u!(7),
            u!(8),
            u!(9),
            byte_source(realm, &arg(args, 10))?,
        ),
        _ => return Ok(None),
    }))
}

fn command(realm: &mut Realm, _: Value, args: &[Value]) -> JsResult<Value> {
    let id = number(realm, args, 0)? as u32;
    let op = arg_str(realm, args, 1)?;
    let Some(command) = parse(realm, &op, args)? else {
        return Ok(response(realm, Err(INVALID_OPERATION)));
    };
    let draws = command.draws();
    let result = canvas2d::store(|store| {
        let record = store.webgl.contexts.get_mut(&id).ok_or(INVALID_OPERATION)?;
        let result = match &mut record.remote {
            Some(remote) => remote.run(&mut record.ctx, command),
            None => record.ctx.execute(command).map_err(|e| e.code()),
        };
        if draws
            && result.is_ok()
            && record
                .ctx
                .framebuffer_binding(rabbithole_webgl::gl::FRAMEBUFFER)
                .unwrap_or(0)
                == 0
        {
            record.dirty = true;
        }
        result
    });
    Ok(response(realm, result))
}

pub(crate) fn install(realm: &mut Realm, target: ObjectId) {
    realm.define_method(target, "webglLimits", 0, limits);
    realm.define_method(target, "webglNew", 7, create);
    realm.define_method(target, "webglResize", 3, resize);
    realm.define_method(target, "webglCall", 2, command);
    realm.define_method(target, "webglLose", 1, lose);
    realm.define_method(target, "webglDiscard", 1, discard);
}

/// Pixel-store arguments: alignment, row length, image height, skip pixels,
/// skip rows, skip images, flip-y, premultiply alpha.
fn unpack_args(realm: &mut Realm, args: &[Value], at: usize) -> JsResult<rabbithole_webgl::Unpack> {
    let n = |realm: &mut Realm, i: usize| -> JsResult<f64> { realm.to_number(arg(args, at + i)) };
    Ok(rabbithole_webgl::Unpack {
        alignment: n(realm, 0)? as u32,
        row_length: n(realm, 1)? as u32,
        image_height: n(realm, 2)? as u32,
        skip_pixels: n(realm, 3)? as u32,
        skip_rows: n(realm, 4)? as u32,
        skip_images: n(realm, 5)? as u32,
        flip_y: realm.to_boolean(&arg(args, at + 6)),
        premultiply: realm.to_boolean(&arg(args, at + 7)),
    })
}
