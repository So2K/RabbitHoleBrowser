//! The same commands on the software renderer and on the graphics card. Needs
//! ANGLE's libraries in `RH_ANGLE` (or next to the test) and is skipped
//! without them.
#![cfg(windows)]

use rabbithole_angle::Drawer;
use rabbithole_webgl::gl::*;
use rabbithole_webgl::{Ask, Command, Context, Init, Order, Recording, Reply, Unpack};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

struct Both {
    software: Context,
    shadow: Context,
    orders: Recording,
    drawer: Drawer,
    _alone: MutexGuard<'static, ()>,
}

/// The display belongs to the process: one drawer at a time.
static ALONE: Mutex<()> = Mutex::new(());

const UNIFORM_BUFFER: u32 = 0x8A11;
const W: u32 = 32;
const H: u32 = 24;

fn drawer() -> Option<(MutexGuard<'static, ()>, Drawer)> {
    let folder = std::env::var_os("RH_ANGLE").map(PathBuf::from).or_else(|| Some(std::env::current_exe().ok()?.parent()?.to_path_buf()))?;
    if !folder.join("libGLESv2.dll").exists() {
        eprintln!("skipped: no ANGLE");
        return None;
    }
    let alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    // (Locals go in reverse order: the drawer before the lock.)
    Some((alone, Drawer::open(&folder).expect("ANGLE opens")))
}

impl Both {
    fn new(version: u32) -> Option<Both> {
        let (alone, drawer) = drawer()?;
        let init = Init { width: W, height: H, version, alpha: true, depth: true, stencil: true };
        let context = || {
            let mut c = if version == 2 { Context::new_webgl2(W, H) } else { Context::new(W, H) }.unwrap();
            c.set_stencil_channel(true);
            c
        };
        let (software, mut shadow) = (context(), context());
        shadow.set_shadow(true);
        let mut orders = Recording::new(1);
        orders.write(&Order::New(1, init));
        Some(Both { software, shadow, orders, drawer, _alone: alone })
    }

    fn run(&mut self, command: Command) -> Reply {
        let entry = self.orders.begin(&command);
        let theirs = self.shadow.execute(command.clone());
        if let Some(entry) = entry {
            self.orders.end(entry, &self.shadow, &theirs);
        }
        self.software.flush();
        let ours = self.software.execute(command.clone());
        assert_eq!(ours.as_ref().err(), theirs.as_ref().err(), "{command:?}");
        if !matches!(command, Command::ReadPixels(..)) {
            assert_eq!(format!("{ours:?}"), format!("{theirs:?}"));
        }
        ours.unwrap_or(Reply::Void)
    }

    fn make(&mut self, command: Command) -> u32 {
        let Reply::Number(n) = self.run(command) else { panic!("no name") };
        n as u32
    }

    fn ask(&mut self, ask: Ask) -> Vec<u8> {
        self.orders.write(&Order::Ask(1, ask));
        let mut answer = None;
        self.drawer.run(&self.orders.take(), |a| answer = Some(a)).expect("the stream runs");
        answer.unwrap()
    }

    fn program(&mut self, vertex: &str, fragment: &str) -> u32 {
        let program = self.make(Command::CreateProgram);
        for (kind, source) in [(VERTEX_SHADER, vertex), (FRAGMENT_SHADER, fragment)] {
            let shader = self.make(Command::CreateShader(kind));
            self.run(Command::ShaderSource(shader, source.into()));
            self.run(Command::CompileShader(shader));
            assert!(matches!(self.run(Command::ShaderStatus(shader)), Reply::Bool(true)));
            self.run(Command::AttachShader(program, shader));
        }
        self.run(Command::LinkProgram(program));
        assert!(matches!(self.run(Command::ProgramStatus(program)), Reply::Bool(true)));
        self.run(Command::UseProgram(program));
        program
    }

    /// A buffer of vertices at `name`'s location.
    fn vertices(&mut self, program: u32, name: &str, size: u32, data: &[f32]) -> u32 {
        let buffer = self.make(Command::CreateBuffer);
        self.run(Command::BindBuffer(ARRAY_BUFFER, buffer));
        self.run(Command::BufferData(ARRAY_BUFFER, data.iter().flat_map(|v| v.to_le_bytes()).collect()));
        let at = self.make(Command::AttribLocation(program, name.into()));
        self.run(Command::EnableAttrib(at, true));
        self.run(Command::AttribPointer(at, size, FLOAT, false, 0, 0));
        buffer
    }

    fn uniform(&mut self, program: u32, name: &str) -> i32 {
        let Reply::Number(n) = self.run(Command::UniformLocation(program, name.into())) else { panic!() };
        assert!(n >= 0., "{name}");
        n as i32
    }

    /// Both pictures agree but for `edge` pixels on the borders of shapes.
    fn same(&mut self, edge: usize) -> Vec<u8> {
        let theirs = self.ask(Ask::Frame);
        self.software.flush();
        let ours = self.software.framebuffer_rgba();
        assert_eq!(ours.len(), theirs.len());
        let bad: Vec<usize> = (0..ours.len() / 4).filter(|i| (0..4).any(|c| ours[i * 4 + c].abs_diff(theirs[i * 4 + c]) > 2)).collect();
        if bad.len() > edge {
            let i = bad[0];
            panic!("{} pixels differ, first at {},{}: {:?} here, {:?} there", bad.len(), i % W as usize, i / W as usize, &ours[i * 4..i * 4 + 4], &theirs[i * 4..i * 4 + 4]);
        }
        theirs
    }
}

const QUAD: [f32; 12] = [-1., -1., 1., -1., -1., 1., -1., 1., 1., -1., 1., 1.];

#[test]
fn shapes_uniforms_scissor_and_blending() {
    let Some(mut b) = Both::new(1) else { return };
    let p = b.program(
        "attribute vec2 late; attribute vec2 at; uniform mat4 turn; varying vec2 v; void main() { v = at + late * 0.0; gl_Position = turn * vec4(at, 0.0, 1.0); }",
        "precision mediump float; uniform vec4 tint[2]; varying vec2 v; void main() { gl_FragColor = v.x < 0.0 ? tint[0] : tint[1]; }",
    );
    b.vertices(p, "at", 2, &QUAD);
    let turn = b.uniform(p, "turn");
    b.run(Command::Matrix(turn, 4, false, vec![0.5, 0., 0., 0., 0., 0.5, 0., 0., 0., 0., 1., 0., 0.25, 0.25, 0., 1.]));
    let (first, second) = (b.uniform(p, "tint[0]"), b.uniform(p, "tint[1]"));
    b.run(Command::Uniform(first, 4, vec![1., 0., 0., 1.]));
    b.run(Command::Uniform(second, 4, vec![0., 0.5, 0., 0.5]));
    b.run(Command::ClearColor([0., 0., 1., 1.]));
    b.run(Command::Clear(COLOR_BUFFER_BIT | DEPTH_BUFFER_BIT));
    b.run(Command::EnableBlend(true));
    b.run(Command::BlendFunc(ONE, ONE_MINUS_SRC_ALPHA, ONE, ONE_MINUS_SRC_ALPHA));
    b.run(Command::DrawArrays(TRIANGLES, 0, 6));
    let frame = b.same(0);
    assert!(frame.chunks(4).any(|p| p == [255, 0, 0, 255]) && frame.chunks(4).any(|p| p == [0, 0, 255, 255]));
    b.run(Command::EnableScissor(true));
    b.run(Command::Scissor(2, 3, 9, 7));
    b.run(Command::ClearColor([1., 1., 0., 1.]));
    b.run(Command::Clear(COLOR_BUFFER_BIT));
    b.same(0);
    // More vertices than there are: refused on both sides, nothing drawn.
    b.run(Command::DrawArrays(TRIANGLES, 0, 7));
    b.same(0);
    // Read back in GL's order.
    let Reply::Bytes(ours) = b.run(Command::ReadPixels(0, 0, 8, 6)) else { panic!() };
    assert_eq!(b.ask(Ask::Pixels(0, 0, 8, 6, 0)), ours);
    // A presented buffer starts anew, whatever the page's state is.
    b.orders.write(&Order::Discard(1));
    b.software.resize(W, H).unwrap();
    b.same(0);
    b.run(Command::Clear(COLOR_BUFFER_BIT));
    b.same(0);
}

#[test]
fn textures_turn_over_and_framebuffers_keep_their_picture() {
    let Some(mut b) = Both::new(1) else { return };
    let p = b.program(
        "attribute vec2 at; varying vec2 v; void main() { v = at * 0.5 + 0.5; gl_Position = vec4(at, 0.0, 1.0); }",
        "precision mediump float; uniform sampler2D image; varying vec2 v; void main() { gl_FragColor = texture2D(image, v); }",
    );
    b.vertices(p, "at", 2, &QUAD);
    let texture = |b: &mut Both| {
        let t = b.make(Command::CreateTexture);
        b.run(Command::BindTexture(TEXTURE_2D, t));
        for (name, v) in [(TEXTURE_MIN_FILTER, NEAREST), (TEXTURE_MAG_FILTER, NEAREST), (TEXTURE_WRAP_S, CLAMP_TO_EDGE), (TEXTURE_WRAP_T, CLAMP_TO_EDGE)] {
            b.run(Command::TexParameter(TEXTURE_2D, name, v as i32));
        }
        t
    };
    let picture = texture(&mut b);
    let rgba = vec![255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 255, 9, 9, 9, 255];
    for (flip, premultiply) in [(false, false), (true, false), (true, true)] {
        b.run(Command::TexImageDom(TEXTURE_2D, 0, RGBA, RGBA, UNSIGNED_BYTE, 2, 2, 1, rgba.clone(), flip, premultiply));
        b.run(Command::DrawArrays(TRIANGLES, 0, 6));
        b.same(0);
        let unpack = Unpack { flip_y: flip, premultiply, ..Unpack::default() };
        b.run(Command::TexImageX(TEXTURE_2D, 0, RGBA, 2, 2, 1, 0, RGBA, UNSIGNED_BYTE, Some(rgba.clone()), unpack));
        b.run(Command::DrawArrays(TRIANGLES, 0, 6));
        b.same(0);
    }
    b.run(Command::TexSubImage(TEXTURE_2D, 0, 1, 0, 1, 1, RGBA, UNSIGNED_BYTE, vec![7, 77, 177, 255]));
    // Into a texture, and that one to the canvas.
    let target = texture(&mut b);
    b.run(Command::TexImage(TEXTURE_2D, 0, RGBA, 16, 16, 0, RGBA, UNSIGNED_BYTE, None));
    let fb = b.make(Command::CreateFramebuffer);
    b.run(Command::BindFramebuffer(FRAMEBUFFER, fb));
    b.run(Command::FramebufferTexture(FRAMEBUFFER, COLOR_ATTACHMENT0, TEXTURE_2D, target, 0));
    b.run(Command::BindTexture(TEXTURE_2D, picture));
    b.run(Command::Viewport(0, 0, 16, 16));
    b.run(Command::DrawArrays(TRIANGLES, 0, 6));
    let Reply::Bytes(ours) = b.run(Command::ReadPixels(0, 0, 16, 16)) else { panic!() };
    assert_eq!(b.ask(Ask::Pixels(0, 0, 16, 16, 0)), ours);
    b.run(Command::BindFramebuffer(FRAMEBUFFER, 0));
    b.run(Command::BindTexture(TEXTURE_2D, target));
    b.run(Command::Viewport(0, 0, W, H));
    b.run(Command::DrawArrays(TRIANGLES, 0, 6));
    b.same(0);
}

#[test]
fn webgl2_blocks_indices_and_stencil() {
    let Some(mut b) = Both::new(2) else { return };
    let p = b.program(
        "#version 300 es\nin vec2 at; layout(std140) uniform Place { vec2 move; float size; }; void main() { gl_Position = vec4(at * size + move, 0.0, 1.0); }",
        "#version 300 es\nprecision highp float; layout(std140) uniform Look { vec4 color; }; out vec4 o; void main() { o = color; }",
    );
    b.vertices(p, "at", 2, &[-1., -1., 1., -1., 1., 1., -1., 1.]);
    let indices = b.make(Command::CreateBuffer);
    b.run(Command::BindBuffer(ELEMENT_ARRAY_BUFFER, indices));
    b.run(Command::BufferData(ELEMENT_ARRAY_BUFFER, [0u16, 1, 2, 0, 2, 3].iter().flat_map(|v| v.to_le_bytes()).collect()));
    for (binding, name, data) in [(1, "Look", vec![0.2f32, 0.4, 0.6, 1.]), (3, "Place", vec![0.25, -0.25, 0.5, 0.])] {
        let block = b.make(Command::UniformBlockIndex(p, name.into()));
        b.run(Command::UniformBlockBinding(p, block, binding));
        let buffer = b.make(Command::CreateBuffer);
        b.run(Command::BindBuffer(UNIFORM_BUFFER, buffer));
        b.run(Command::BufferData(UNIFORM_BUFFER, data.iter().flat_map(|v| v.to_le_bytes()).collect()));
        b.run(Command::BindBufferRange(UNIFORM_BUFFER, binding, buffer, 0., 0.));
    }
    // The stencil lets the second one through only where the first was not.
    b.run(Command::EnableStencil(true));
    b.run(Command::StencilState([ALWAYS, 1, 255, KEEP, KEEP, REPLACE, 255, ALWAYS, 1, 255, KEEP, KEEP, REPLACE, 255]));
    b.run(Command::DrawElements(TRIANGLES, 6, UNSIGNED_SHORT, 0));
    b.same(0);
    b.run(Command::StencilState([NOTEQUAL, 1, 255, KEEP, KEEP, KEEP, 255, NOTEQUAL, 1, 255, KEEP, KEEP, KEEP, 255]));
    b.run(Command::BufferSubData(UNIFORM_BUFFER, 0, [0f32, 0., 0.8].iter().flat_map(|v| v.to_le_bytes()).collect()));
    b.run(Command::DrawElementsInstanced(TRIANGLES, 6, UNSIGNED_SHORT, 0, 2));
    b.same(0);
    // An index too far is refused on both sides.
    b.run(Command::DrawElements(TRIANGLES, 6, UNSIGNED_SHORT, 2));
    assert_eq!(b.ask(Ask::Buffer(ELEMENT_ARRAY_BUFFER, 2, 4)), [1, 0, 2, 0]);
    let before = b.ask(Ask::Samples);
    b.run(Command::EnableStencil(false));
    b.run(Command::DrawElements(TRIANGLES, 6, UNSIGNED_SHORT, 0));
    assert!(b.ask(Ask::Samples) > before);
}

#[test]
fn damaged_streams_end_the_drawer_and_not_the_process() {
    let Some((_alone, mut drawer)) = drawer() else { return };
    assert!(drawer.renderer().is_some_and(|name| name.contains("ANGLE")));
    assert!(drawer.run(&[250, 1, 2], |_| ()).is_err());
    let mut orders = Recording::new(1);
    orders.write(&Order::Run(1, Command::CreateProgram, 1));
    assert!(drawer.run(&orders.take(), |_| ()).is_err(), "a context that is not there");
    let huge = Init { width: 1 << 20, height: 1 << 20, version: 2, alpha: true, depth: true, stencil: true };
    orders.write(&Order::New(1, huge));
    // One context too large ends only that one.
    orders.write(&Order::Ask(1, Ask::Frame));
    let mut answer = None;
    assert!(drawer.run(&orders.take(), |a| answer = Some(a)).is_ok());
    assert_eq!(answer, Some(Vec::new()));
}

#[test]
fn every_kind_of_drawing_buffer_opens() {
    let Some((_alone, mut drawer)) = drawer() else { return };
    let mut orders = Recording::new(1);
    let mut id = 0;
    for version in [1, 2] {
        for bits in 0..8u32 {
            id += 1;
            let init = Init { width: 300, height: 150, version, alpha: bits & 1 != 0, depth: bits & 2 != 0, stencil: bits & 4 != 0 };
            orders.write(&Order::New(id, init));
            orders.write(&Order::Ask(id, Ask::Pixels(0, 0, 1, 1, 0)));
            let mut answer = None;
            assert!(drawer.run(&orders.take(), |a| answer = Some(a)).is_ok(), "{init:?}");
            let pixel = [0, 0, 0, if init.alpha { 0 } else { 255 }];
            assert_eq!(answer.as_deref(), Some(&pixel[..]), "{init:?}");
        }
    }
}
