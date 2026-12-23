//! The window on the video card (Windows, Direct3D 11): the page from its
//! tiles, the interface from its list of shapes (`sheet`), and the moving
//! background of the start page, all as instances of one quad and one shader.
//!
//! A tile or a letter goes up once and stays in video memory, so a picture is
//! a few hundred instances and one or two draw calls, whatever moved. The
//! picture is composed over the window by the system (DirectComposition):
//! when the device is lost the visual goes away and the window shows what the
//! canvas path paints. At rest nothing here runs.

use std::sync::Arc;
use std::time::{Duration, Instant};

use rabbithole_engine::gfx::{host_text, snap_baseline, Canvas, Color, FontContext, FontId, Image, Rect};
use windows::core::{Interface, Result};
use windows::Win32::Foundation::{E_FAIL, HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice, IDCompositionDevice, IDCompositionTarget, IDCompositionVisual};
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;

use super::gpu::exec::{execute, Batch, SceneBackend, Target};
use super::gpu::scene::{Blend, IRect};
use super::gpu::tile_cache::TileCache;
use super::gpu::ui::{cache_config, SceneJob};
use super::icons::{self, Icon};
use super::sheet::{Shape, Sheet};
use super::win_present::Rows;

mod atlas;
use atlas::Atlas;

const VERTEX: &[u8] = include_bytes!("screen.vs.cso");
const PIXEL: &[u8] = include_bytes!("screen.ps.cso");

/// What the start page's background looks like.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Backdrop {
    /// 1 orbit, 2 flower, 3 dots.
    pub kind: u32,
    pub ground: Color,
    pub ink: Color,
    pub spark: Color,
    pub strength: f32,
}

/// One picture of the window.
pub struct Picture<'a> {
    pub sheet: &'a Sheet,
    pub fonts: &'a FontContext,
    pub canvas: &'a Canvas,
    /// The page from tiles; without it the page is on `canvas`.
    pub scene: Option<&'a SceneJob>,
    /// The page's place, px.
    pub area: Rect,
    /// Device px per logical px.
    pub scale: f32,
    /// What shows where nothing is drawn.
    pub behind: Color,
    /// Radius of the scroll's blur, px (only with `scene`).
    pub blur: usize,
    /// How much of the page before is left.
    pub fading: Option<f32>,
    pub backdrop: Option<Backdrop>,
}

/// Quads of the shader, see `PS` in screen.hlsl.
mod kind {
    pub const RECT: u32 = 0;
    pub const ROUND: u32 = 1;
    pub const BORDER: u32 = 2;
    pub const SHADOW: u32 = 3;
    pub const RING: u32 = 4;
    pub const INK: u32 = 5;
    pub const SPRITE: u32 = 6;
    pub const TILE: u32 = 16;
    pub const TILE_OVER: u32 = 17;
    pub const SOLID: u32 = 18;
    pub const SOLID_OVER: u32 = 19;
    pub const PAINTED: u32 = 20;
    pub const OLD: u32 = 21;
    pub const BLURRED: u32 = 22;
    pub const MOVED: u32 = 23;
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Quad {
    rect: [f32; 4],
    clip: [f32; 4],
    shape: [f32; 4],
    p: [f32; 4],
    color: [u8; 4],
    other: [u8; 4],
    kind: [u32; 2],
}

/// The shader's constants.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Frame {
    target: [f32; 2],
    dpi: f32,
    blur: f32,
    area: [f32; 4],
    pointer: [f32; 2],
    light: f32,
    fade: f32,
    ground: [f32; 3],
    backdrop: u32,
    ink: [f32; 3],
    strength: f32,
    spark: [f32; 3],
    time: f32,
}

type View = ID3D11ShaderResourceView;

/// A texture of the window's size.
struct Sheetful {
    texture: ID3D11Texture2D,
    view: View,
    target: Option<ID3D11RenderTargetView>,
    used: Instant,
}

struct Output {
    swap: IDXGISwapChain1,
    target: Option<ID3D11RenderTargetView>,
    composition: IDCompositionDevice,
    // Hold the picture in the window.
    root: IDCompositionTarget,
    _visual: IDCompositionVisual,
}

struct Gpu {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: Option<Output>,
    size: (u32, u32),
    constants: ID3D11Buffer,
    quads: Option<(ID3D11Buffer, usize)>,
    glyphs: Atlas<InkKey, (i32, i32)>,
    sprites: Atlas<(usize, u32, u32), Arc<Image>>,
    tiles: Option<(ID3D11Texture2D, View, u32)>,
    cache: TileCache,
    painted: Option<Sheetful>,
    rows: Rows,
    page: Option<Sheetful>,
    /// The page before, and its place.
    old: Option<(Sheetful, Rect)>,
    /// The page of the last picture, to draw it again when it leaves.
    last_page: Vec<Quad>,
    last_area: Rect,
    /// All of the last picture, to draw it again when only the background moves.
    last: Vec<Quad>,
    last_frame: Option<Frame>,
    behind: Color,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum InkKey {
    Glyph(FontId, u16, u32, u8),
    Icon(Icon, u32),
}

fn need<T>(v: Option<T>) -> Result<T> {
    v.ok_or_else(|| E_FAIL.into())
}

fn rgba(c: Color) -> [u8; 4] {
    [c.r, c.g, c.b, c.a]
}

fn bgra(v: u32) -> [u8; 4] {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8, (v >> 24) as u8]
}

/// Whole pixels a box touches.
fn touched(r: Rect, by: f32) -> [f32; 4] {
    let (x, y) = ((r.x - by).floor(), (r.y - by).floor());
    [x, y, (r.right() + by).ceil() - x, (r.bottom() + by).ceil() - y]
}

fn texture(device: &ID3D11Device, (w, h, n): (u32, u32, u32), format: DXGI_FORMAT, target: bool) -> Result<(ID3D11Texture2D, View)> {
    let bind = D3D11_BIND_SHADER_RESOURCE.0 | if target { D3D11_BIND_RENDER_TARGET.0 } else { 0 };
    let desc = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: n, Format: format, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: bind as u32, ..Default::default() };
    let (mut t, mut v) = (None, None);
    // SAFETY: plain COM calls with live arguments.
    unsafe {
        device.CreateTexture2D(&desc, None, Some(&mut t))?;
        let t = need(t)?;
        device.CreateShaderResourceView(&t, None, Some(&mut v))?;
        Ok((t, need(v)?))
    }
}

/// Write `rows` rows of `w` texels of `size` bytes, `stride` texels apart, at `(x, y)` of a slice.
fn write<T: Copy>(context: &ID3D11DeviceContext, t: &ID3D11Texture2D, slice: u32, (x, y, w, h): (u32, u32, u32, u32), data: &[T], stride: usize) {
    if w == 0 || h == 0 || stride < w as usize || data.len() < (h as usize - 1) * stride + w as usize {
        return;
    }
    let to = D3D11_BOX { left: x, top: y, front: 0, right: x + w, bottom: y + h, back: 1 };
    // SAFETY: the check above covers every texel the copy reads.
    unsafe { context.UpdateSubresource(t, slice, Some(&to), data.as_ptr().cast(), (stride * size_of::<T>()) as u32, 0) }
}

impl Gpu {
    /// Without a window the pictures go nowhere but can be read back.
    fn new(hwnd: Option<HWND>, driver: D3D_DRIVER_TYPE, size: (u32, u32)) -> Result<Gpu> {
        // SAFETY: plain COM calls with live arguments; the window outlives this or the calls fail.
        unsafe {
            let (mut device, mut context) = (None, None);
            let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS;
            let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_0];
            D3D11CreateDevice(None, driver, HMODULE::default(), flags, Some(&levels), D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
            let (device, context) = (need(device)?, need(context)?);
            let output = match hwnd {
                Some(hwnd) => Some(Output::new(&device, hwnd, size)?),
                None => None,
            };
            let (mut vertex, mut pixel, mut constants, mut layout, mut blend, mut raster) = (None, None, None, None, None, None);
            device.CreateVertexShader(VERTEX, None, Some(&mut vertex))?;
            device.CreatePixelShader(PIXEL, None, Some(&mut pixel))?;
            let desc = D3D11_BUFFER_DESC { ByteWidth: size_of::<Frame>() as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() };
            device.CreateBuffer(&desc, None, Some(&mut constants))?;
            let part = |name: windows::core::PCSTR, index, format, at| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, SemanticIndex: index, Format: format, InputSlot: 0, AlignedByteOffset: at, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1 };
            let parts = [
                part(windows::core::s!("RECT"), 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 0),
                part(windows::core::s!("CLIP"), 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 16),
                part(windows::core::s!("SHAPE"), 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 32),
                part(windows::core::s!("PARAMS"), 0, DXGI_FORMAT_R32G32B32A32_FLOAT, 48),
                part(windows::core::s!("COLOR"), 0, DXGI_FORMAT_R8G8B8A8_UNORM, 64),
                part(windows::core::s!("COLOR"), 1, DXGI_FORMAT_R8G8B8A8_UNORM, 68),
                part(windows::core::s!("KIND"), 0, DXGI_FORMAT_R32G32_UINT, 72),
            ];
            device.CreateInputLayout(&parts, VERTEX, Some(&mut layout))?;
            // Premultiplied source over.
            let mut desc = D3D11_BLEND_DESC::default();
            desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D11_BLEND_ONE,
                DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D11_BLEND_OP_ADD,
                SrcBlendAlpha: D3D11_BLEND_ONE,
                DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D11_BLEND_OP_ADD,
                RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
            };
            device.CreateBlendState(&desc, Some(&mut blend))?;
            let desc = D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, DepthClipEnable: true.into(), ..Default::default() };
            device.CreateRasterizerState(&desc, Some(&mut raster))?;
            // All of this stays bound: there is one pipeline.
            let constants = need(constants)?;
            context.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            context.IASetInputLayout(&need(layout)?);
            context.VSSetShader(&need(vertex)?, None);
            context.PSSetShader(&need(pixel)?, None);
            context.VSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
            context.PSSetConstantBuffers(0, Some(&[Some(constants.clone())]));
            context.OMSetBlendState(&need(blend)?, None, u32::MAX);
            context.RSSetState(&need(raster)?);
            let glyphs = Atlas::new(&device, 1024, DXGI_FORMAT_R8_UNORM)?;
            let sprites = Atlas::new(&device, 512, DXGI_FORMAT_B8G8R8A8_UNORM)?;
            Ok(Gpu { device, context, output, size, constants, quads: None, glyphs, sprites, tiles: None, cache: TileCache::new(cache_config()), painted: None, rows: Rows::default(), page: None, old: None, last_page: Vec::new(), last_area: Rect::default(), last: Vec::new(), last_frame: None, behind: Color::BLACK })
        }
    }

    fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        if self.size == size {
            return Ok(());
        }
        (self.painted, self.page, self.old) = (None, None, None);
        self.rows.forget();
        self.last_page.clear();
        self.last.clear();
        if let Some(o) = &mut self.output {
            // SAFETY: nothing refers to the buffers any more.
            unsafe {
                self.context.OMSetRenderTargets(None, None);
                o.target = None;
                self.context.Flush();
                o.swap.ResizeBuffers(0, size.0, size.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
            }
        }
        self.size = size;
        Ok(())
    }

    fn sheetful(&self, target: bool) -> Result<Sheetful> {
        let (texture, view) = texture(&self.device, (self.size.0, self.size.1, 1), DXGI_FORMAT_B8G8R8A8_UNORM, target)?;
        let mut t = None;
        if target {
            // SAFETY: a live texture made for this.
            unsafe { self.device.CreateRenderTargetView(&texture, None, Some(&mut t))? };
        }
        Ok(Sheetful { texture, view, target: t, used: Instant::now() })
    }

    /// Bring the painted canvas up: the rows that changed, or only `parts`.
    fn upload_canvas(&mut self, canvas: &Canvas, parts: Option<&[IRect]>, moving: bool) -> Result<()> {
        if self.painted.is_none() {
            self.painted = Some(self.sheetful(false)?);
            self.rows.forget();
        }
        let p = self.painted.as_mut().expect("made above");
        p.used = Instant::now();
        let (w, h) = (canvas.width as usize, canvas.height as usize);
        if let Some(parts) = parts {
            self.rows.forget();
            for r in parts {
                let (x, y) = (r.x.max(0) as usize, r.y.max(0) as usize);
                let (rw, rh) = ((r.w.max(0) as usize).min(w.saturating_sub(x)), (r.h.max(0) as usize).min(h.saturating_sub(y)));
                write(&self.context, &p.texture, 0, (x as u32, y as u32, rw as u32, rh as u32), canvas.data.get(y * w + x..).unwrap_or(&[]), w);
            }
            return Ok(());
        }
        let (y0, y1) = self.rows.span(&canvas.data, w, h, moving);
        if y0 < y1 {
            write(&self.context, &p.texture, 0, (0, y0 as u32, w as u32, (y1 - y0) as u32), &canvas.data[y0 * w..], w);
        }
        Ok(())
    }

    /// The page as quads, and how many of them scroll with it; its new tiles go up.
    fn page_quads(&mut self, pic: &Picture) -> Result<(Vec<Quad>, usize)> {
        let a = pic.area;
        let area = IRect::new(a.x.floor() as i32, a.y.floor() as i32, (a.right().ceil() - a.x.floor()) as i32, (a.bottom().ceil() - a.y.floor()) as i32);
        let Some(job) = pic.scene else {
            self.upload_canvas(pic.canvas, None, pic.blur > 0)?;
            let r = [area.x as f32, area.y as f32, area.w as f32, area.h as f32];
            return Ok((vec![Quad { rect: r, p: [r[0], r[1], 0.0, 0.0], other: [255; 4], kind: [kind::PAINTED, 0], ..Default::default() }], 1));
        };
        if !job.patches.is_empty() {
            self.upload_canvas(pic.canvas, Some(&job.patches), false)?;
        }
        let mut cache = std::mem::replace(&mut self.cache, TileCache::new(cache_config()));
        let mut pass = Pass { gpu: self, area, quads: Vec::new(), base: 0, error: None };
        let done = execute(&mut cache, &job.plan, job.epoch, &mut pass);
        let (quads, base, error) = (pass.quads, pass.base, pass.error);
        self.cache = cache;
        if let Some(e) = error {
            return Err(e);
        }
        done.map_err(|e| windows::core::Error::new(E_FAIL, format!("{e:?}")))?;
        Ok((quads, base))
    }

    /// The interface as quads; `None` when an atlas ran full on the way.
    fn sheet_quads(&mut self, sheet: &Sheet, fonts: &FontContext) -> Option<Vec<Quad>> {
        let mut out = Vec::with_capacity(sheet.items.len() * 4);
        let mut lifts: Vec<(f32, f32)> = sheet.groups.iter().map(|g| (g.alpha.clamp(0.0, 1.0), g.up.round())).collect();
        lifts.push((1.0, 0.0));
        for item in &sheet.items {
            let (alpha, up) = lifts[item.group.map_or(lifts.len() - 1, |g| g as usize)];
            let fade = |c: Color| rgba(if alpha < 1.0 { c.scale_alpha(alpha) } else { c });
            let clip = [item.clip.x.floor(), item.clip.y.floor() - up, item.clip.right().ceil(), item.clip.bottom().ceil() - up];
            let lift = |r: &Rect| Rect::new(r.x, r.y - up, r.w, r.h);
            let shape = |r: Rect| [r.x, r.y, r.w, r.h];
            let base = Quad { clip, other: [255; 4], ..Default::default() };
            match &item.shape {
                Shape::Rect(r, c) => {
                    let r = lift(r);
                    out.push(Quad { rect: touched(r, 0.0), shape: shape(r), color: fade(*c), kind: [kind::RECT, 0], ..base });
                }
                Shape::Round(r, radius, c) => {
                    let r = lift(r);
                    out.push(Quad { rect: touched(r, 0.5), shape: shape(r), p: [*radius, 0.0, 0.0, 0.0], color: fade(*c), kind: [kind::ROUND, 0], ..base });
                }
                Shape::Border { r, radius, width, color } => {
                    let r = lift(r);
                    out.push(Quad { rect: touched(r, 0.5), shape: shape(r), p: [*radius, *width, 0.0, 0.0], color: fade(*color), kind: [kind::BORDER, 0], ..base });
                }
                Shape::Shadow { r, radius, drop, blur, color } => {
                    let r = lift(r).translate(0.0, *drop);
                    let sigma = (blur / 2.0).max(0.5);
                    out.push(Quad { rect: touched(r, sigma * 3.0), shape: shape(r), p: [*radius, sigma, 0.0, 0.0], color: fade(*color), kind: [kind::SHADOW, 0], ..base });
                }
                Shape::Ring { center, radius, width, part, color, track } => {
                    let d = radius + width / 2.0;
                    let r = Rect::new(center.0 - d, center.1 - d - up, 2.0 * d, 2.0 * d);
                    out.push(Quad { rect: touched(r, 0.5), shape: shape(r), p: [*radius, width / 2.0, *part, 0.0], color: fade(*color), other: fade(*track), kind: [kind::RING, 0], ..base });
                }
                Shape::Icon { icon, x, y, size, color } => {
                    let key = InkKey::Icon(*icon, size.to_bits());
                    let (spot, _) = match self.glyphs.get(&key) {
                        Some(k) => k,
                        None => {
                            let (n, px) = icon_ink(*icon, *size);
                            self.glyphs.put(&self.context, key, (n, n), &px, (0, 0))?
                        }
                    };
                    let rect = [x - 1.0, y - 1.0 - up, spot.w as f32, spot.h as f32];
                    out.push(Quad { rect, p: [spot.x as f32, spot.y as f32, 0.0, 0.0], color: fade(*color), kind: [kind::INK, 0], ..base });
                }
                Shape::Image(image, r) => {
                    let quad = self.sprite(image, lift(r))?;
                    out.push(Quad { color: fade(Color::WHITE), clip, ..quad });
                }
                Shape::Text { font, size, text, x, baseline, color } => {
                    for g in fonts.shape(*font, *size, text, 0.0) {
                        if g.glyph == ZERO_WIDTH {
                            continue;
                        }
                        let gx = x + g.x + g.dx;
                        if let Some(c) = fonts.color_glyph(g.font, g.glyph, *size) {
                            let r = Rect::new(gx + c.left, baseline - up - g.dy - c.top, c.width, c.height);
                            let quad = self.sprite(&c.image, r)?;
                            out.push(Quad { color: fade(Color::WHITE), clip, ..quad });
                            continue;
                        }
                        // The same quarter of a pixel as `Canvas::draw_text`.
                        let quarters = (gx * 4.0).round() as i32;
                        let (cell, quarter) = (quarters.div_euclid(4), quarters.rem_euclid(4) as u8);
                        let key = InkKey::Glyph(g.font, g.glyph, size.to_bits(), quarter);
                        let (spot, (left, top)) = match self.glyphs.get(&key) {
                            Some(k) => k,
                            None => {
                                let b = fonts.rasterize_subpixel(g.font, g.glyph, *size, quarter);
                                self.glyphs.put(&self.context, key, (b.width, b.height), &b.coverage, (b.left, b.top))?
                            }
                        };
                        if spot.w > 0 {
                            let rect = [(cell + left) as f32, (snap_baseline(baseline - g.dy) - top) as f32 - up, spot.w as f32, spot.h as f32];
                            out.push(Quad { rect, p: [spot.x as f32, spot.y as f32, f32::from(host_text::enabled()), 0.0], color: fade(*color), kind: [kind::INK, 0], ..base });
                        }
                    }
                }
            }
        }
        Some(out)
    }

    /// `image` at the size of `r`, on whole pixels.
    fn sprite(&mut self, image: &Arc<Image>, r: Rect) -> Option<Quad> {
        let (w, h) = ((r.w.round() as u32).clamp(1, 256), (r.h.round() as u32).clamp(1, 256));
        // (The entry holds the image, so the address of its pixels stays its own.)
        let key = (image.pixels().as_ptr() as usize, w, h);
        let (spot, _) = match self.sprites.get(&key) {
            Some(k) => k,
            None => self.sprites.put(&self.context, key, (w, h), &shrink(image, w, h), image.clone())?,
        };
        let rect = [r.x.round(), r.y.round(), w as f32, h as f32];
        Some(Quad { rect, p: [spot.x as f32, spot.y as f32, 0.0, 0.0], other: [255; 4], kind: [kind::SPRITE, 0], ..Default::default() })
    }

    fn wipe(&self, target: &ID3D11RenderTargetView, c: Color) {
        let c = [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, 1.0];
        // SAFETY: a live target of this device.
        unsafe { self.context.ClearRenderTargetView(target, &c) }
    }

    /// Draw `quads` over what `target` holds.
    fn draw(&mut self, target: &ID3D11RenderTargetView, frame: &Frame, quads: &[Quad]) -> Result<()> {
        if quads.is_empty() {
            return Ok(());
        }
        // SAFETY: plain COM calls with live arguments; the copies stay inside the buffers.
        unsafe {
            if self.quads.as_ref().is_none_or(|q| q.1 < quads.len()) {
                let room = quads.len().next_power_of_two().max(512);
                let desc = D3D11_BUFFER_DESC { ByteWidth: (room * size_of::<Quad>()) as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() };
                let mut b = None;
                self.device.CreateBuffer(&desc, None, Some(&mut b))?;
                self.quads = Some((need(b)?, room));
            }
            let c = &self.context;
            let buffer = &self.quads.as_ref().expect("made above").0;
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut map))?;
            std::ptr::copy_nonoverlapping(quads.as_ptr(), map.pData.cast(), quads.len());
            c.Unmap(buffer, 0);
            c.UpdateSubresource(&self.constants, 0, None, (frame as *const Frame).cast(), 0, 0);
            c.IASetVertexBuffers(0, 1, Some(&Some(buffer.clone())), Some(&(size_of::<Quad>() as u32)), Some(&0));
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: self.size.0 as f32, Height: self.size.1 as f32, MaxDepth: 1.0, ..Default::default() }]));
            // What is drawn into cannot be read: first off, then on.
            c.PSSetShaderResources(0, Some(&[const { None }; 6]));
            c.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
            let own = |s: Option<&Sheetful>| s.filter(|s| s.target.as_ref() != Some(target)).map(|s| s.view.clone());
            c.PSSetShaderResources(0, Some(&[Some(self.glyphs.view.clone()), Some(self.sprites.view.clone()), self.tiles.as_ref().map(|t| t.1.clone()), own(self.painted.as_ref()), own(self.page.as_ref()), own(self.old.as_ref().map(|o| &o.0))]));
            c.DrawInstanced(4, quads.len() as u32, 0, 0);
        }
        Ok(())
    }

    /// Draw the whole picture into `target`.
    fn picture(&mut self, target: &ID3D11RenderTargetView, pic: &Picture, frame: Frame) -> Result<()> {
        let (mut quads, base) = self.page_quads(pic)?;
        self.last_page.clone_from(&quads);
        self.last_area = pic.area;
        if pic.blur > 0 && base > 0 {
            if self.page.is_none() {
                self.page = Some(self.sheetful(true)?);
            }
            let page = self.page.as_mut().expect("made above");
            page.used = Instant::now();
            let to = need(page.target.clone())?;
            self.wipe(&to, pic.behind);
            self.draw(&to, &frame, &quads[..base])?;
            // What does not scroll stays sharp over it.
            quads.splice(..base, [whole(pic.area, kind::BLURRED, 1.0)]);
        }
        if let (Some(k), Some((_, was))) = (pic.fading, &self.old) {
            quads.push(whole(was.intersect(&pic.area), kind::OLD, k));
        }
        // (Icons of pages long closed are not held for ever.)
        if self.sprites.len() > 200 {
            self.sprites.clear();
        }
        let mut ui = self.sheet_quads(pic.sheet, pic.fonts);
        if ui.is_none() {
            // A texture is full, likely of things no longer shown.
            self.glyphs.clear();
            self.sprites.clear();
            ui = self.sheet_quads(pic.sheet, pic.fonts);
        }
        while ui.is_none() {
            let (a, b) = (self.glyphs.grow(&self.device)?, self.sprites.grow(&self.device)?);
            if !a && !b {
                return Err(E_FAIL.into());
            }
            ui = self.sheet_quads(pic.sheet, pic.fonts);
        }
        let ui = ui.unwrap_or_default();
        quads.extend(ui);
        self.wipe(target, pic.behind);
        self.draw(target, &frame, &quads)?;
        self.last = quads;
        self.behind = pic.behind;
        self.last_frame = Some(frame);
        // Large textures the last picture did not need go after a while.
        let old = |s: &Option<Sheetful>| s.as_ref().is_some_and(|s| s.used.elapsed() > KEEP);
        if old(&self.painted) {
            self.painted = None;
        }
        if old(&self.page) {
            self.page = None;
        }
        if pic.fading.is_none() {
            self.old = None;
        }
        Ok(())
    }

    /// Keep the page of the last picture to fade it out.
    fn keep_page(&mut self) -> Result<bool> {
        let Some(frame) = self.last_frame.filter(|_| !self.last_page.is_empty()) else { return Ok(false) };
        let old = self.sheetful(true)?;
        let area = self.last_area;
        let quads = std::mem::take(&mut self.last_page);
        self.draw(&need(old.target.clone())?, &frame, &quads)?;
        self.old = Some((old, area));
        Ok(true)
    }

    fn target(&mut self) -> Result<ID3D11RenderTargetView> {
        let o = self.output.as_mut().ok_or(E_FAIL)?;
        if o.target.is_none() {
            // SAFETY: the swap chain is live.
            unsafe {
                let buffer: ID3D11Texture2D = o.swap.GetBuffer(0)?;
                self.device.CreateRenderTargetView(&buffer, None, Some(&mut o.target))?;
            }
        }
        need(o.target.clone())
    }
}

/// A large texture is kept this long after its last use.
const KEEP: Duration = Duration::from_secs(5);
const ZERO_WIDTH: u16 = u16::MAX;

fn whole(a: Rect, kind: u32, alpha: f32) -> Quad {
    let r = [a.x.floor(), a.y.floor(), a.right().ceil() - a.x.floor(), a.bottom().ceil() - a.y.floor()];
    Quad { rect: r, p: [r[0], r[1], 0.0, 0.0], other: [255, 255, 255, (alpha.clamp(0.0, 1.0) * 255.0 + 0.5) as u8], kind: [kind, 0], ..Default::default() }
}

/// Coverage of an icon with a pixel of room around it, and its side.
fn icon_ink(icon: Icon, size: f32) -> (u32, Vec<u8>) {
    let n = (size.ceil() as u32 + 2).min(256);
    let mut c = Canvas::new(n, n);
    icons::paint(&mut c, icon, 1.0, 1.0, size, Color::BLACK);
    (n, c.data.iter().map(|p| 255 - *p as u8).collect())
}

/// The current picture of `image` as `w` x `h` premultiplied pixels: the mean
/// of what each covers.
fn shrink(image: &Image, w: u32, h: u32) -> Vec<u32> {
    let (px, iw, ih) = (image.pixels(), image.width as usize, image.height as usize);
    let mut out = Vec::with_capacity((w * h) as usize);
    if iw == 0 || ih == 0 || px.len() < iw * ih * 4 {
        out.resize((w * h) as usize, 0);
        return out;
    }
    // Source pixels and how much of each falls on the `i`th of `n`.
    let spans = |n: u32, len: usize| -> Vec<Vec<(usize, f32)>> {
        let k = len as f32 / n as f32;
        (0..n).map(|i| {
            if k < 1.0 {
                // Larger than it is: between the two nearest.
                let at = ((i as f32 + 0.5) * k - 0.5).clamp(0.0, (len - 1) as f32);
                let a = at as usize;
                return vec![(a, 1.0 - at.fract()), ((a + 1).min(len - 1), at.fract())];
            }
            let (from, to) = (i as f32 * k, (i + 1) as f32 * k);
            (from as usize..(to.ceil() as usize).min(len)).map(|s| (s, ((s + 1) as f32).min(to) - (s as f32).max(from))).filter(|s| s.1 > 0.0).collect()
        }).collect()
    };
    let (columns, rows) = (spans(w, iw), spans(h, ih));
    for row in &rows {
        for column in &columns {
            let (mut sum, mut total) = ([0.0f32; 4], 0.0);
            for (y, wy) in row {
                for (x, wx) in column {
                    let p = &px[(y * iw + x) * 4..][..4];
                    let k = wx * wy;
                    let a = p[3] as f32 * k;
                    for i in 0..3 {
                        sum[i] += p[i] as f32 * a / 255.0;
                    }
                    sum[3] += a;
                    total += k;
                }
            }
            let v = sum.map(|v| (v / total.max(1e-6) + 0.5) as u32);
            out.push(v[3] << 24 | v[0] << 16 | v[1] << 8 | v[2]);
        }
    }
    out
}

/// Collects what `execute` asks for.
struct Pass<'a> {
    gpu: &'a mut Gpu,
    area: IRect,
    quads: Vec<Quad>,
    /// The first quads are the page's own ground, under all layers.
    base: usize,
    error: Option<windows::core::Error>,
}

impl SceneBackend for Pass<'_> {
    fn reserve_slots(&mut self, n: u32) {
        let had = self.gpu.tiles.as_ref().map_or(0, |t| t.2);
        if n <= had {
            return;
        }
        // It grows with what is on show; most pages need little.
        let room = n.next_multiple_of(32).min((cache_config().capacity_slots as u32).max(n));
        match texture(&self.gpu.device, (256, 256, room), DXGI_FORMAT_B8G8R8A8_UNORM, false) {
            Ok((t, v)) => {
                if let Some((from, _, _)) = &self.gpu.tiles {
                    for i in 0..had {
                        // SAFETY: both arrays hold slice `i` of the same size and format.
                        unsafe { self.gpu.context.CopySubresourceRegion(&t, i, 0, 0, 0, from, i, None) };
                    }
                }
                self.gpu.tiles = Some((t, v, room));
            }
            Err(e) => self.error = Some(e),
        }
    }

    fn upload(&mut self, slot: u32, x: u32, y: u32, w: u32, h: u32, pixels: &[u32], stride: usize) {
        if let Some((t, _, n)) = self.gpu.tiles.as_ref().filter(|_| x + w <= 256 && y + h <= 256) {
            if slot < *n {
                write(&self.gpu.context, t, slot, (x, y, w, h), pixels, stride);
            }
        }
    }

    fn begin(&mut self, _target: (u32, u32)) {}

    fn draw(&mut self, b: &Batch) {
        for i in b.instances {
            let d = i.dest;
            let mut q = Quad {
                rect: [d.x as f32, d.y as f32, d.w as f32, d.h as f32],
                p: [i.src.0 as f32, i.src.1 as f32, 0.0, 0.0],
                other: [255, 255, 255, i.fade as u8],
                ..Default::default()
            };
            q.kind = match (b.target, i.slot, b.blend) {
                // The bars around the page are in the list of shapes.
                (Target::Window, _, _) if d.x >= self.area.x + self.area.w || d.y >= self.area.y + self.area.h || d.x + d.w <= self.area.x || d.y + d.h <= self.area.y => continue,
                (Target::Window, _, _) => [kind::PAINTED, 0],
                (Target::Array, ..0, Blend::Opaque) => [kind::SOLID, 0],
                (Target::Array, ..0, Blend::Over) => [kind::SOLID_OVER, 0],
                (Target::Array, s, Blend::Opaque) => [kind::TILE, s as u32],
                (Target::Array, s, Blend::Over) => [kind::TILE_OVER, s as u32],
            };
            if i.slot < 0 {
                q.color = bgra(i.color);
            }
            if let Some(x) = i.xf.filter(|_| i.slot >= 0) {
                q.kind[0] = kind::MOVED;
                q.shape = [x.inv[0], x.inv[1], x.inv[2], x.inv[3]];
                q.p = [x.inv[4], x.inv[5], x.base.0 as f32, x.base.1 as f32];
                q.clip = [x.origin.0 as f32, x.origin.1 as f32, x.cell.0 as f32, x.cell.1 as f32];
            }
            self.quads.push(q);
        }
        if (b.target, b.blend) == (Target::Array, Blend::Opaque) {
            self.base = self.quads.len();
        }
    }

    fn end(&mut self) {}
}

impl Output {
    fn new(device: &ID3D11Device, hwnd: HWND, size: (u32, u32)) -> Result<Output> {
        // SAFETY: plain COM calls with live arguments.
        unsafe {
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
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
                AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                ..Default::default()
            };
            let swap = factory.CreateSwapChainForComposition(device, &desc, None)?;
            let composition: IDCompositionDevice = DCompositionCreateDevice(&dxgi)?;
            let root = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            visual.SetContent(&swap)?;
            root.SetRoot(&visual)?;
            Ok(Output { swap, target: None, composition, root, _visual: visual })
        }
    }
}

impl Drop for Output {
    /// The window shows its own surface again.
    fn drop(&mut self) {
        // SAFETY: live objects.
        unsafe {
            let _ = self.root.SetRoot(None);
            let _ = self.composition.Commit();
        }
    }
}

/// The motion of the background: it eases in and out, follows the pointer
/// and rests when nobody is there.
struct Sky {
    time: f32,
    speed: f32,
    fade: f32,
    light: f32,
    pointer: [f32; 2],
    to: Option<[f32; 2]>,
    touched: Instant,
    last: Option<Instant>,
    away: bool,
}

/// Motion ends when nobody has touched the pointer for this long.
const REST: Duration = Duration::from_secs(90);

impl Default for Sky {
    fn default() -> Sky {
        Sky { time: 0.0, speed: 1.0, fade: 0.0, light: 0.0, pointer: [-9999.0; 2], to: None, touched: Instant::now(), last: None, away: false }
    }
}

fn ease(v: f32, to: f32, rate: f32, dt: f32) -> f32 {
    let n = to + (v - to) * (-rate * dt).exp();
    if (n - to).abs() < 0.004 { to } else { n }
}

impl Sky {
    fn step(&mut self, shown: bool) {
        if !shown {
            (self.fade, self.last) = (0.0, None);
            return;
        }
        if self.last.is_none() {
            self.touched = Instant::now();
        }
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(0.0, |t| (now - t).as_secs_f32().min(0.1));
        let lively = !self.away && self.touched.elapsed() < REST;
        self.speed = ease(self.speed, if lively { 1.0 } else { 0.0 }, 5.0, dt);
        self.fade = ease(self.fade, 1.0, 5.0, dt);
        self.light = ease(self.light, if self.to.is_some() && !self.away { 1.0 } else { 0.0 }, 6.0, dt);
        if let Some(t) = self.to {
            self.pointer = [ease(self.pointer[0], t[0], 14.0, dt), ease(self.pointer[1], t[1], 14.0, dt)];
        }
        self.time += dt * self.speed;
    }

    fn moving(&self) -> bool {
        self.last.is_some() && (self.speed > 0.0 || self.fade < 1.0 || self.away && self.light > 0.0 || !self.away && self.touched.elapsed() < REST)
    }
}

/// The browser's end: a device when one can be had.
#[derive(Default)]
pub struct Screen {
    gpu: Option<Gpu>,
    /// How many times the device was lost or could not be made.
    failures: u32,
    sky: Sky,
}

impl Screen {
    /// Is the video card to draw the window? `RH_GPU=0` leaves it to the processor.
    pub fn wanted(&self) -> bool {
        static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        !cfg!(test) && self.failures < 3 && !*OFF.get_or_init(|| std::env::var("RH_GPU").as_deref() == Ok("0"))
    }

    fn frame(&mut self, pic: &Picture, size: (u32, u32)) -> Frame {
        self.sky.step(pic.backdrop.is_some());
        let a = pic.area;
        let rgb = |c: Color| [c.r, c.g, c.b].map(|v| v as f32 / 255.0);
        let none = Backdrop { kind: 0, ground: Color::BLACK, ink: Color::BLACK, spark: Color::BLACK, strength: 0.0 };
        let b = pic.backdrop.unwrap_or(none);
        let s = &self.sky;
        Frame {
            target: [size.0 as f32, size.1 as f32],
            dpi: pic.scale,
            blur: pic.blur.min(60) as f32,
            area: [a.x.floor(), a.y.floor(), a.right().ceil(), a.bottom().ceil()],
            pointer: [s.pointer[0] - a.x, s.pointer[1] - a.y],
            light: s.light,
            fade: s.fade,
            ground: rgb(b.ground),
            backdrop: b.kind,
            ink: rgb(b.ink),
            strength: b.strength,
            spark: rgb(b.spark),
            time: s.time,
        }
    }

    /// Show `pic` in the window. False: nothing was shown, and the caller
    /// paints the window itself.
    pub fn present(&mut self, hwnd: isize, pic: &Picture) -> bool {
        let size = (pic.canvas.width, pic.canvas.height);
        if size.0 == 0 || size.1 == 0 {
            return false;
        }
        let frame = self.frame(pic, size);
        let mut show = || -> Result<()> {
            if self.gpu.is_none() {
                self.gpu = Some(Gpu::new(Some(HWND(hwnd as *mut _)), D3D_DRIVER_TYPE_HARDWARE, size)?);
            }
            let gpu = self.gpu.as_mut().expect("made above");
            gpu.resize(size)?;
            let first = gpu.last_frame.is_none();
            let target = gpu.target()?;
            gpu.picture(&target, pic, frame)?;
            let o = gpu.output.as_ref().ok_or(E_FAIL)?;
            // SAFETY: the swap chain is live. (The clock keeps the pace.)
            unsafe {
                o.swap.Present(0, DXGI_PRESENT(0)).ok()?;
                if first {
                    o.composition.Commit()?;
                }
            }
            Ok(())
        };
        match show() {
            Ok(()) => true,
            Err(e) => {
                self.failures += 1;
                self.gpu = None;
                eprintln!("rabbithole: the window is drawn by the processor: {e}");
                false
            }
        }
    }

    /// Show the last picture with the background a moment later. False: the
    /// whole picture has to be made.
    pub fn go_on(&mut self) -> bool {
        self.sky.step(true);
        let s = &self.sky;
        let Some(gpu) = self.gpu.as_mut().filter(|g| !g.last.is_empty()) else { return false };
        let Some(mut frame) = gpu.last_frame.filter(|f| f.backdrop != 0 && f.blur == 0.0) else { return false };
        frame.pointer = [s.pointer[0] - frame.area[0], s.pointer[1] - frame.area[1]];
        (frame.light, frame.fade, frame.time) = (s.light, s.fade, s.time);
        let quads = std::mem::take(&mut gpu.last);
        let shown = gpu.target().and_then(|t| {
            gpu.wipe(&t, gpu.behind);
            gpu.draw(&t, &frame, &quads)
        }).and_then(|()| {
            let o = gpu.output.as_ref().ok_or(E_FAIL)?;
            // SAFETY: the swap chain is live.
            unsafe { o.swap.Present(0, DXGI_PRESENT(0)).ok() }
        });
        gpu.last = quads;
        gpu.last_frame = Some(frame);
        // (A lost device comes up again in `present`.)
        shown.is_ok()
    }

    /// The page on show is about to be replaced. False: it cannot fade.
    pub fn keep_page(&mut self) -> bool {
        self.gpu.as_mut().is_some_and(|g| g.keep_page().unwrap_or(false))
    }

    /// The window went out of sight for long, or closes.
    pub fn release(&mut self) {
        self.gpu = None;
    }

    /// The background moves: another picture is needed.
    pub fn moving(&self) -> bool {
        self.gpu.is_some() && self.sky.moving()
    }

    /// The pointer in window px, or nowhere.
    pub fn pointer(&mut self, at: Option<(f32, f32)>) {
        let s = &mut self.sky;
        // Coming in from outside, the light starts where the pointer is.
        if let (Some(p), None, true) = (at, s.to, s.light < 0.05) {
            s.pointer = [p.0, p.1];
        }
        s.to = at.map(|p| [p.0, p.1]);
        s.touched = Instant::now();
    }

    /// The window came to the front or left it.
    pub fn active(&mut self, on: bool) {
        self.sky.away = !on;
        self.sky.touched = Instant::now();
    }
}

/// How bare a page pixel is (as `Behind` in the shader): 255 the background
/// itself, 0 anything drawn.
#[cfg(test)]
pub(super) fn bareness(px: u32, ground: u32) -> u8 {
    let d = |shift: u32| ((px >> shift & 255) as i32 - (ground >> shift & 255) as i32).unsigned_abs();
    255 - (d(0).max(d(8)).max(d(16)) * 50).min(255) as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use rabbithole_engine::gfx::{Color, Family};
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_WARP;

    const SIZE: (u32, u32) = (420, 300);

    /// A picture drawn by Windows' software device, read back.
    struct Bench {
        gpu: Gpu,
        out: Sheetful,
    }

    impl Bench {
        fn new() -> Bench {
            let gpu = Gpu::new(None, D3D_DRIVER_TYPE_WARP, SIZE).expect("software device");
            let out = gpu.sheetful(true).unwrap();
            Bench { gpu, out }
        }

        fn draw(&mut self, screen: &mut Screen, pic: &Picture) -> Canvas {
            let frame = screen.frame(pic, SIZE);
            let to = self.out.target.clone().unwrap();
            self.gpu.picture(&to, pic, frame).expect("a picture");
            self.read()
        }

        fn read(&self) -> Canvas {
            let mut desc = D3D11_TEXTURE2D_DESC::default();
            let mut copy = None;
            let mut out = Canvas::new(SIZE.0, SIZE.1);
            // SAFETY: a staging copy of the live texture, read inside its rows.
            unsafe {
                self.out.texture.GetDesc(&mut desc);
                (desc.Usage, desc.BindFlags, desc.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
                self.gpu.device.CreateTexture2D(&desc, None, Some(&mut copy)).unwrap();
                let copy = copy.unwrap();
                self.gpu.context.CopyResource(&copy, &self.out.texture);
                let mut map = D3D11_MAPPED_SUBRESOURCE::default();
                self.gpu.context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
                for y in 0..SIZE.1 as usize {
                    let row = std::slice::from_raw_parts(map.pData.cast::<u8>().add(y * map.RowPitch as usize).cast::<u32>(), SIZE.0 as usize);
                    let to = &mut out.data[y * SIZE.0 as usize..][..SIZE.0 as usize];
                    to.iter_mut().zip(row).for_each(|(t, p)| *t = p & 0xffffff);
                }
                self.gpu.context.Unmap(&copy, 0);
            }
            out
        }
    }

    fn picture<'a>(sheet: &'a Sheet, fonts: &'a FontContext, canvas: &'a Canvas) -> Picture<'a> {
        Picture { sheet, fonts, canvas, scene: None, area: Rect::new(0.0, 0.0, SIZE.0 as f32, SIZE.1 as f32), scale: 1.0, behind: Color::BLACK, blur: 0, fading: None, backdrop: None }
    }

    /// The largest and the mean difference of a channel in `r`.
    fn apart(a: &Canvas, b: &Canvas, r: (u32, u32, u32, u32)) -> (u32, f32) {
        let (mut most, mut sum) = (0, 0);
        for y in r.1..r.1 + r.3 {
            for x in r.0..r.0 + r.2 {
                let i = (y * a.width + x) as usize;
                for s in [0, 8, 16] {
                    let d = (a.data[i] >> s & 255).abs_diff(b.data[i] >> s & 255);
                    (most, sum) = (most.max(d), sum + d);
                }
            }
        }
        (most, sum as f32 / (r.2 * r.3 * 3) as f32)
    }

    fn page() -> Canvas {
        let mut c = Canvas::new(SIZE.0, SIZE.1);
        for (i, p) in c.data.iter_mut().enumerate() {
            let (x, y) = (i as u32 % SIZE.0, i as u32 / SIZE.0);
            *p = 0x202428 + (x / 40 % 2 + y / 40 % 2) * 0x040404;
        }
        c
    }

    #[test]
    fn the_card_draws_the_shapes_as_the_canvas_does() {
        let fonts = FontContext::new();
        let font = fonts.select(Family::Sans, 400, false);
        let (white, blue) = (Color::rgb(0xe8, 0xea, 0xed), Color::rgb(0x4c, 0x8b, 0xf5));
        let mut s = Sheet::default();
        // (Where it is, how far one pixel and the mean may be off.)
        let mut checks = Vec::new();
        s.fill_rect(Rect::new(10.0, 10.0, 80.0, 20.0), blue);
        s.fill_rect(Rect::new(10.0, 34.0, 80.0, 6.0), blue.with_alpha(120));
        checks.push(("boxes", (0, 0, 100, 45), 2, 0.5));
        s.fill_rounded_rect(Rect::new(110.0, 10.0, 90.0, 30.0), 9.0, white);
        s.border(Rect::new(210.0, 10.0, 90.0, 30.0), 9.0, 1.0, white);
        checks.push(("rounded", (105, 5, 200, 40), 60, 1.0));
        for (i, icon) in [Icon::Back, Icon::Reload, Icon::Star, Icon::Lock, Icon::Search].into_iter().enumerate() {
            s.icon(icon, 10.0 + i as f32 * 30.0, 60.0, 24.0, white);
        }
        checks.push(("icons", (0, 50, 170, 40), 3, 0.3));
        s.draw_text(&fonts, font, 15.0, "Quick brown fox, быстрая лиса 0123", 10.3, 120.0, white);
        s.draw_text(&fonts, font, 13.0, "small dark text on light", 10.0, 140.0, Color::BLACK);
        checks.push(("text", (0, 100, 420, 50), 8, 0.3));
        s.push_clip(Rect::new(10.0, 150.0, 60.0, 20.0));
        s.draw_text(&fonts, font, 15.0, "this one is cut short here", 10.0, 165.0, white);
        s.pop_clip();
        checks.push(("clip", (0, 148, 420, 24), 8, 0.3));
        s.shadow(Rect::new(40.0, 200.0, 120.0, 60.0), 10.0, 6.0, 20.0, Color::rgba(0, 0, 0, 120));
        // (A shadow is always under its box.)
        s.fill_rounded_rect(Rect::new(40.0, 200.0, 120.0, 60.0), 10.0, blue);
        checks.push(("shadow", (10, 180, 180, 115), 60, 1.0));
        s.ring((240.0, 220.0), 20.0, 4.0, 0.4, blue, white);
        checks.push(("ring", (210, 190, 60, 60), 255, 6.0));
        s.begin_group(super::super::sheet::Group { r: Rect::new(280.0, 180.0, 120.0, 80.0), alpha: 0.5, up: 4.0 });
        s.fill_rect(Rect::new(300.0, 200.0, 60.0, 30.0), blue);
        s.end_group();
        checks.push(("group", (280, 180, 120, 80), 3, 0.5));

        let canvas = page();
        let mut by_hand = page();
        s.replay(&mut by_hand, &fonts);
        let mut bench = Bench::new();
        let mut screen = Screen::default();
        let got = bench.draw(&mut screen, &picture(&s, &fonts, &canvas));
        if let Ok(dir) = std::env::var("RH_SHOTS") {
            for (c, name) in [(&got, "card"), (&by_hand, "canvas")] {
                let px: Vec<u8> = c.data.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
                std::fs::write(format!("{dir}/{name}.png"), rabbithole_engine::gfx::diff::encode_png(&px, c.width, c.height).unwrap()).unwrap();
            }
        }
        let mut wrong = Vec::new();
        for (what, r, most, mean) in checks {
            let d = apart(&got, &by_hand, r);
            if d.0 > most || d.1 > mean {
                wrong.push((what, d));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
        // Again, all from the atlas: the same picture.
        let again = bench.draw(&mut screen, &picture(&s, &fonts, &canvas));
        assert_eq!(apart(&got, &again, (0, 0, SIZE.0, SIZE.1)).0, 0);
    }

    /// The shader weighs a letter as the canvas does.
    #[test]
    fn letters_have_the_same_weight_on_the_card() {
        let mut bench = Bench::new();
        let ramp: Vec<u8> = (0..=255).collect();
        let key = InkKey::Glyph(FontContext::new().select(Family::Sans, 400, false), 1, 0, 0);
        let (spot, _) = bench.gpu.glyphs.put(&bench.gpu.context, key, (256, 1), &ramp, (0, 0)).unwrap();
        for c in [Color::BLACK, Color::rgb(70, 70, 70), Color::rgb(140, 140, 140), Color::rgb(200, 200, 200), Color::WHITE] {
            let fonts = FontContext::new();
            let (sheet, mut canvas) = (Sheet::default(), page());
            let ground = if c.r > 127 { 0 } else { 0xffffff };
            canvas.data.fill(ground);
            let mut screen = Screen::default();
            let pic = picture(&sheet, &fonts, &canvas);
            bench.draw(&mut screen, &pic);
            let q = Quad { rect: [0.0, 0.0, 256.0, 1.0], clip: [0.0, 0.0, 256.0, 1.0], p: [spot.x as f32, spot.y as f32, 1.0, 0.0], color: rgba(c), other: [255; 4], kind: [kind::INK, 0], ..Default::default() };
            let frame = screen.frame(&pic, SIZE);
            let to = bench.out.target.clone().unwrap();
            bench.gpu.draw(&to, &frame, &[q]).unwrap();
            let got = bench.read();
            for (i, a) in host_text::table(c).iter().enumerate() {
                let (a, g) = (*a as f32 / 255.0, (ground & 255) as f32);
                let want = c.r as f32 * a + g * (1.0 - a);
                assert!(((got.data[i] & 255) as f32 - want).abs() < 2.0, "{c:?} at {i}: {} for {want}", got.data[i] & 255);
            }
        }
    }

    #[test]
    fn the_page_before_fades_and_blur_keeps_flat_places() {
        let fonts = FontContext::new();
        let sheet = Sheet::default();
        let (mut a, mut b) = (Canvas::new(SIZE.0, SIZE.1), Canvas::new(SIZE.0, SIZE.1));
        a.data.fill(0x000000);
        b.data.fill(0x808080);
        let mut bench = Bench::new();
        let mut screen = Screen::default();
        bench.draw(&mut screen, &picture(&sheet, &fonts, &a));
        assert!(bench.gpu.keep_page().unwrap());
        let mid = bench.draw(&mut screen, &Picture { fading: Some(0.5), ..picture(&sheet, &fonts, &b) });
        assert!((mid.data[5000] & 255).abs_diff(0x40) <= 1, "{:x}", mid.data[5000]);
        let blurred = bench.draw(&mut screen, &Picture { blur: 12, ..picture(&sheet, &fonts, &b) });
        assert_eq!(blurred.data[5000], 0x808080);
        assert_eq!(blurred.data[3], 0x808080, "the edge has nothing to mix in");
    }

    #[test]
    fn the_background_shows_only_where_the_page_is_bare() {
        let fonts = FontContext::new();
        let sheet = Sheet::default();
        let ground = Color::rgb(10, 12, 16);
        let mut c = Canvas::new(SIZE.0, SIZE.1);
        c.data.fill(ground.to_u32() & 0xffffff);
        for p in &mut c.data[..SIZE.0 as usize * 40] {
            *p = 0xc0c0c0;
        }
        let mut bench = Bench::new();
        for kind in 1..=3 {
            let mut screen = Screen::default();
            screen.sky.fade = 1.0;
            let b = Backdrop { kind, ground, ink: Color::rgb(90, 160, 255), spark: Color::rgb(255, 120, 80), strength: 1.0 };
            let got = bench.draw(&mut screen, &Picture { backdrop: Some(b), ..picture(&sheet, &fonts, &c) });
            assert!(got.data[..SIZE.0 as usize * 40].iter().all(|p| *p == 0xc0c0c0), "{kind}");
            let lit = got.data[SIZE.0 as usize * 40..].iter().filter(|p| **p != ground.to_u32() & 0xffffff).count();
            assert!(lit > 500, "background {kind} is empty: {lit}");
        }
    }
}
