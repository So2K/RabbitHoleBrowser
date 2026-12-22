//! The moving background of the start page (Windows): a Direct3D layer the
//! system composes over the window, under nothing but its own mask. The page
//! itself stays with the software rasterizer; the mask says where its bare
//! background shows, and only there the shader draws.
//!
//! A thread of its own owns the device. It exists only while a start page is
//! on show (and [`KEEP`] after that), so browsing costs no graphics memory,
//! and it stops drawing whenever the window is not in front.
//!
//! Nothing here is needed for the browser to work: when the device cannot be
//! made, the start page has a plain background.

use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use rabbithole_engine::gfx::Color;

/// What the layer draws.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scene {
    /// The shader's `Kind`.
    pub kind: u32,
    pub ground: Color,
    pub ink: Color,
    pub spark: Color,
    pub strength: f32,
    /// Device px per logical px.
    pub scale: f32,
}

/// Where the page is in the window and which of its pixels are bare.
#[derive(Debug, Clone, PartialEq)]
pub struct Cover {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub mask: Vec<u8>,
}

enum Msg {
    Show(Scene, Option<Cover>),
    Pointer(Option<(f32, f32)>),
    Active(bool),
    Hide,
}

/// The device is kept this long after the start page is gone.
const KEEP: Duration = Duration::from_secs(8);
/// Motion ends when nobody has touched the pointer for this long.
const REST: Duration = Duration::from_secs(90);

/// How bare a page pixel is: 255 the background itself, 0 anything drawn.
pub(super) fn bareness(px: u32, ground: u32) -> u8 {
    let d = |shift: u32| ((px >> shift & 255) as i32 - (ground >> shift & 255) as i32).unsigned_abs();
    let d = d(0).max(d(8)).max(d(16));
    // Steep: the quiet fields and cards are only a few steps off the ground.
    255 - (d * 50).min(255) as u8
}

/// The mask of the page area `(x, y, w, h)` of a window canvas.
pub fn cover(canvas: &[u32], stride: usize, (x, y, w, h): (usize, usize, usize, usize), ground: Color) -> Cover {
    let ground = ground.to_u32() & 0xff_ffff;
    let mut mask = Vec::with_capacity(w * h);
    for row in canvas.chunks_exact(stride).skip(y).take(h) {
        mask.extend(row[x..x + w].iter().map(|p| if p & 0xff_ffff == ground { 255 } else { bareness(*p, ground) }));
    }
    let h = mask.len() / w.max(1);
    Cover { x: x as i32, y: y as i32, w: w as u32, h: h as u32, mask }
}

/// The browser's end of the layer.
#[derive(Default)]
pub struct Layer {
    thread: Option<(Sender<Msg>, std::thread::JoinHandle<()>)>,
    shown: Option<(Scene, Cover)>,
    /// How many times the device was lost or could not be made.
    failures: std::sync::Arc<std::sync::atomic::AtomicU32>,
    inactive: bool,
}

impl Layer {
    pub fn visible(&self) -> bool {
        self.shown.is_some()
    }

    /// No working device; no point in preparing masks. A lost device (a
    /// driver update, sleep) is made again a few times.
    pub fn failed(&self) -> bool {
        self.failures.load(std::sync::atomic::Ordering::Relaxed) >= 3
    }

    fn send(&mut self, msg: Msg) -> bool {
        let gone = match &self.thread {
            Some((t, _)) => t.send(msg).is_err(),
            None => true,
        };
        if gone {
            self.thread = None;
        }
        !gone
    }

    /// Draw `scene` over the bare pixels of `cover` in the window `hwnd`.
    pub fn show(&mut self, hwnd: isize, scene: Scene, cover: Cover) {
        if self.failed() {
            return;
        }
        // A thread that ended (rested too long, lost its device) may have
        // left messages unread.
        if self.thread.as_ref().is_some_and(|t| t.1.is_finished()) {
            (self.thread, self.shown) = (None, None);
        }
        let same = self.shown.as_ref().is_some_and(|s| s.1 == cover);
        if same && self.shown.as_ref().is_some_and(|s| s.0 == scene) {
            return;
        }
        if !self.send(Msg::Show(scene, (!same).then(|| cover.clone()))) {
            let (tx, rx) = channel();
            let _ = tx.send(Msg::Active(!self.inactive));
            let _ = tx.send(Msg::Show(scene, Some(cover.clone())));
            let failures = self.failures.clone();
            let run = move || {
                if let Err(e) = gpu::run(hwnd, rx) {
                    failures.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    eprintln!("rabbithole: the start page stays plain: {e}");
                }
            };
            self.thread = std::thread::Builder::new().name("backdrop".into()).spawn(run).ok().map(|t| (tx, t));
        }
        self.shown = Some((scene, cover));
    }

    pub fn hide(&mut self) {
        if self.shown.take().is_some() {
            self.send(Msg::Hide);
        }
    }

    /// The pointer in window px, or nowhere.
    pub fn pointer(&mut self, at: Option<(f32, f32)>) {
        if let Some((_, c)) = &self.shown {
            let (x, y) = (c.x as f32, c.y as f32);
            self.send(Msg::Pointer(at.map(|p| (p.0 - x, p.1 - y))));
        }
    }

    /// The window came to the front or left it.
    pub fn active(&mut self, on: bool) {
        self.inactive = !on;
        if self.thread.is_some() {
            self.send(Msg::Active(on));
        }
    }
}

impl Drop for Layer {
    /// The window must outlive everything attached to it.
    fn drop(&mut self) {
        if let Some((tx, thread)) = self.thread.take() {
            drop(tx);
            let _ = thread.join();
        }
    }
}

mod gpu {
    use super::*;
    use windows::core::{Interface, Result};
    use windows::Win32::Foundation::{HMODULE, HWND};
    use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST};
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::Graphics::Gdi::{GetDC, GetDeviceCaps, ReleaseDC, VREFRESH};

    const VERTEX: &[u8] = include_bytes!("backdrop.vs.cso");
    const PIXEL: &[u8] = include_bytes!("backdrop.ps.cso");

    /// The shader's constant buffer.
    #[repr(C, align(16))]
    #[derive(Clone, Copy)]
    struct Frame {
        size: [f32; 2],
        dpi: f32,
        time: f32,
        pointer: [f32; 2],
        light: f32,
        fade: f32,
        ground: [f32; 3],
        kind: u32,
        ink: [f32; 3],
        strength: f32,
        spark: [f32; 3],
        pad: f32,
    }

    struct Gpu {
        device: ID3D11Device,
        context: ID3D11DeviceContext,
        constants: ID3D11Buffer,
        swap: IDXGISwapChain1,
        target: Option<ID3D11RenderTargetView>,
        mask: Option<(ID3D11Texture2D, ID3D11ShaderResourceView)>,
        size: (u32, u32),
        composition: IDCompositionDevice,
        visual: IDCompositionVisual,
        // Holds the visual in the window.
        root: IDCompositionTarget,
        attached: bool,
        /// The visual has a new place that is not committed yet.
        moved: bool,
        vertex: ID3D11VertexShader,
        pixel: ID3D11PixelShader,
    }

    fn need<T>(v: Option<T>) -> Result<T> {
        v.ok_or_else(|| windows::Win32::Foundation::E_POINTER.into())
    }

    impl Gpu {
        fn new(hwnd: HWND, size: (u32, u32)) -> Result<Gpu> {
            // SAFETY: plain COM calls with live arguments; the window outlives the layer or the calls fail.
            unsafe {
                let (mut device, mut context) = (None, None);
                let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
                let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
                D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
                let (device, context) = (need(device)?, need(context)?);
                let dxgi: IDXGIDevice1 = device.cast()?;
                dxgi.SetMaximumFrameLatency(1)?;
                let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
                let desc = DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                    ..Default::default()
                };
                let swap = factory.CreateSwapChainForComposition(&device, &desc, None)?;
                let (mut vertex, mut pixel, mut constants) = (None, None, None);
                device.CreateVertexShader(VERTEX, None, Some(&mut vertex))?;
                device.CreatePixelShader(PIXEL, None, Some(&mut pixel))?;
                let desc = D3D11_BUFFER_DESC { ByteWidth: std::mem::size_of::<Frame>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
                device.CreateBuffer(&desc, None, Some(&mut constants))?;
                let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
                let root = composition.CreateTargetForHwnd(hwnd, true)?;
                let visual = composition.CreateVisual()?;
                visual.SetContent(&swap)?;
                Ok(Gpu { device, context, constants: need(constants)?, swap, target: None, mask: None, size, composition, visual, root, attached: false, moved: false, vertex: need(vertex)?, pixel: need(pixel)? })
            }
        }

        fn cover(&mut self, c: &Cover) -> Result<()> {
            // SAFETY: as in `new`; the upload reads exactly `w * h` mask bytes.
            unsafe {
                let size = (c.w, c.h);
                if self.size != size {
                    self.context.ClearState();
                    self.target = None;
                    self.context.Flush();
                    self.swap.ResizeBuffers(0, c.w, c.h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                    self.size = size;
                    self.mask = None;
                }
                if self.mask.is_none() {
                    let desc = D3D11_TEXTURE2D_DESC {
                        Width: c.w,
                        Height: c.h,
                        MipLevels: 1,
                        ArraySize: 1,
                        Format: DXGI_FORMAT_R8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        Usage: D3D11_USAGE_DEFAULT,
                        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
                        ..Default::default()
                    };
                    let (mut texture, mut view) = (None, None);
                    self.device.CreateTexture2D(&desc, None, Some(&mut texture))?;
                    let texture = need(texture)?;
                    self.device.CreateShaderResourceView(&texture, None, Some(&mut view))?;
                    self.mask = Some((texture, need(view)?));
                }
                if let Some((texture, _)) = self.mask.as_ref().filter(|_| c.mask.len() == c.w as usize * c.h as usize) {
                    self.context.UpdateSubresource(texture, 0, None, c.mask.as_ptr().cast(), c.w, 0);
                }
                // Takes effect with the next frame, see `draw`.
                self.visual.SetOffsetX2(c.x as f32)?;
                self.visual.SetOffsetY2(c.y as f32)?;
                self.moved = true;
                Ok(())
            }
        }

        fn draw(&mut self, frame: &Frame, interval: u32) -> Result<()> {
            // SAFETY: as in `new`; the constant buffer is exactly one `Frame`.
            unsafe {
                if self.target.is_none() {
                    let buffer: ID3D11Texture2D = self.swap.GetBuffer(0)?;
                    self.device.CreateRenderTargetView(&buffer, None, Some(&mut self.target))?;
                }
                self.context.UpdateSubresource(&self.constants, 0, None, (frame as *const Frame).cast(), 0, 0);
                self.context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                self.context.VSSetShader(&self.vertex, None);
                self.context.PSSetShader(&self.pixel, None);
                self.context.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: self.size.0 as f32, Height: self.size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
                self.context.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
                self.context.PSSetShaderResources(0, Some(&[self.mask.as_ref().map(|m| m.1.clone())]));
                self.context.OMSetRenderTargets(Some(&[self.target.clone()]), None);
                self.context.Draw(3, 0);
                self.swap.Present(interval, DXGI_PRESENT(0)).ok()?;
                if std::mem::take(&mut self.moved) {
                    self.composition.Commit()?;
                }
                self.attach(true)
            }
        }

        /// Put the visual into the window, or take it out.
        fn attach(&mut self, on: bool) -> Result<()> {
            if self.attached == on {
                return Ok(());
            }
            self.attached = on;
            // SAFETY: as in `new`.
            unsafe {
                if on { self.root.SetRoot(&self.visual)? } else { self.root.SetRoot(None)? }
                self.composition.Commit()
            }
        }
    }

    /// Frames of the display per frame of ours: about sixty a second.
    fn interval(hwnd: HWND) -> u32 {
        // SAFETY: the DC is released right away.
        let hz = unsafe {
            let dc = GetDC(Some(hwnd));
            let hz = GetDeviceCaps(Some(dc), VREFRESH);
            ReleaseDC(Some(hwnd), dc);
            hz
        };
        ((hz as f32 / 60.0).round() as u32).clamp(1, 4)
    }

    /// Eases `v` towards `to`; `rate` is per second.
    fn ease(v: f32, to: f32, rate: f32, dt: f32) -> f32 {
        let n = to + (v - to) * (-rate * dt).exp();
        if (n - to).abs() < 0.004 { to } else { n }
    }

    /// The layer's thread, until the browser drops its end, the start page
    /// is gone for long enough, or an error.
    pub(super) fn run(hwnd: isize, rx: Receiver<Msg>) -> Result<()> {
        let hwnd = HWND(hwnd as *mut _);
        let interval = interval(hwnd);
        let mut gpu: Option<Gpu> = None;
        let mut scene: Option<Scene> = None;
        let (mut active, mut touched) = (true, Instant::now());
        let (mut time, mut speed, mut fade, mut light) = (0.0f32, 1.0f32, 0.0f32, 0.0f32);
        let (mut pointer, mut to) = ([-9999.0f32; 2], None::<[f32; 2]>);
        let (mut last, mut dirty) = (Instant::now(), true);
        loop {
            let lively = active && touched.elapsed() < REST;
            let still = speed == if lively { 1.0 } else { 0.0 } && !lively && fade == 1.0 && !dirty;
            let mut next = match (scene.is_some(), still) {
                (false, _) => rx.recv_timeout(KEEP),
                (true, true) => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                (true, false) => rx.try_recv().map_err(|e| match e {
                    std::sync::mpsc::TryRecvError::Empty => RecvTimeoutError::Timeout,
                    std::sync::mpsc::TryRecvError::Disconnected => RecvTimeoutError::Disconnected,
                }),
            };
            if still || scene.is_none() {
                last = Instant::now();
            }
            loop {
                match next {
                    Ok(Msg::Show(s, cover)) => {
                        if let Some(c) = cover.filter(|c| c.w > 0 && c.h > 0) {
                            if gpu.is_none() {
                                gpu = Some(Gpu::new(hwnd, (c.w, c.h))?);
                                last = Instant::now();
                            }
                            gpu.as_mut().expect("made above").cover(&c)?;
                        }
                        if scene.is_none() {
                            (fade, touched) = (0.0, Instant::now());
                        }
                        (scene, dirty) = (Some(s), true);
                    }
                    Ok(Msg::Pointer(p)) => {
                        // Coming in from outside, the light starts where the pointer is.
                        if let (Some(p), None) = (p, to) {
                            if light < 0.05 {
                                pointer = [p.0, p.1];
                            }
                        }
                        to = p.map(|p| [p.0, p.1]);
                        (touched, dirty) = (Instant::now(), true);
                    }
                    Ok(Msg::Active(on)) => (active, touched) = (on, Instant::now()),
                    Ok(Msg::Hide) => {
                        scene = None;
                        if let Some(g) = &mut gpu {
                            g.attach(false)?;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) if scene.is_none() => return Ok(()),
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                    Err(RecvTimeoutError::Timeout) => break,
                }
                next = match rx.try_recv() {
                    Ok(m) => Ok(m),
                    Err(_) => break,
                };
            }
            let (Some(s), Some(g)) = (scene, &mut gpu) else { continue };
            let dt = last.elapsed().as_secs_f32().min(0.1);
            last = Instant::now();
            speed = ease(speed, if active && touched.elapsed() < REST { 1.0 } else { 0.0 }, 5.0, dt);
            fade = ease(fade, 1.0, 5.0, dt);
            light = ease(light, if to.is_some() && active { 1.0 } else { 0.0 }, 6.0, dt);
            if let Some(t) = to {
                pointer = [ease(pointer[0], t[0], 14.0, dt), ease(pointer[1], t[1], 14.0, dt)];
            }
            time += dt * speed;
            dirty = light != if to.is_some() && active { 1.0 } else { 0.0 } || speed != 0.0 || to.is_some_and(|t| t != pointer);
            let rgb = |c: Color| [c.r, c.g, c.b].map(|v| v as f32 / 255.0);
            let frame = Frame {
                size: [g.size.0 as f32, g.size.1 as f32],
                dpi: s.scale,
                time,
                pointer,
                light,
                fade,
                ground: rgb(s.ground),
                kind: s.kind,
                ink: rgb(s.ink),
                strength: s.strength,
                spark: rgb(s.spark),
                pad: 0.0,
            };
            let begun = Instant::now();
            g.draw(&frame, interval)?;
            // A hidden window does not wait for the display: keep the pace.
            if begun.elapsed() < Duration::from_millis(3) {
                std::thread::sleep(Duration::from_millis(14));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mask_is_the_bare_background() {
        let g = Color::rgb(0x1e, 0x1d, 0x1b);
        let mut px = vec![g.to_u32(); 6 * 4];
        px[6 + 2] = 0x00ff_ffff; // text
        px[6 + 3] = g.to_u32() + 2; // its soft edge
        let c = cover(&px, 6, (1, 1, 4, 3), g);
        assert_eq!((c.x, c.y, c.w, c.h, c.mask.len()), (1, 1, 4, 3, 12));
        assert_eq!((c.mask[0], c.mask[1]), (255, 0));
        assert!((100..255).contains(&c.mask[2]), "{:?}", c.mask);
        // An area reaching past the canvas keeps only the rows there are.
        assert_eq!(cover(&px, 6, (0, 2, 6, 9), g).h, 2);
    }
}
