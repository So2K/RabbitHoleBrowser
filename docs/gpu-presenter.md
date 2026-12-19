# GPU presenter (experimental)

GPU composition is enabled by default on Android and opt-in on desktop.
The software rasterizer paints page tiles and layers. The GPU combines
them with the browser UI, video and embedded frames. If a scene cannot
be represented by these layers, the CPU composes the whole window and
the GPU presents that canvas as one quad.

## Controls

- Settings page, "GPU compositing (experimental)" (Android). Turning it off applies at
  once; turning it on applies when the browser comes back from the background
  (or restarts): a window the CPU path has locked cannot be given to EGL.
- `debug.rabbithole.gpu` = `0` or `1` (Android property) or `RH_GPU=0|1`: an
  explicit value wins over the setting. Both are read once per process.
- Forced failures for testing, read about once a second:
  `debug.rabbithole.gpu_fail` = `init`, `swap` or `ctx` (or `RH_GPU_FAIL`).
- Measurements: the existing `debug.rabbithole.scrollstats` lines carry the
  present counters of both paths (see below).

## Android threads and lifecycle

The GL context is current on one thread, the `rh-present` thread that already
presents the CPU path; the UI thread never touches GL. The double buffer and
the coalescing of the CPU path are unchanged: the UI hands over a painted
canvas, only the newest waiting frame is shown, and the buffer goes back.

When the app is suspended the UI drains the present thread and asks it to
release: the GPU state (context, textures, window surface) is destroyed on
the present thread before the native window goes away. The next frame after
a resume creates it again. A GPU error (context creation, shader, a lost
context, a failed swap) is logged, the GPU state is destroyed (so the CPU can
lock the window again) and that frame is presented by the CPU. The next
window (the app coming back from the background) tries the GPU again, at most
twice more (`policy::MAX_RETRIES`); after that the session stays on the CPU
path. (The same window cannot be retried: once the CPU has locked it, EGL
fails with `EGL_BAD_ALLOC`; measured on the A50.)

## Layout of `app/src/gui/gpu/`

| file | what |
| --- | --- |
| `policy.rs` | flag, forced failures, retry counter, which image is in step with the last canvas. Pure. |
| `backend.rs` | the `Backend` trait (textures, uploads, quads, scissor) and `Quad`/`IRect`. |
| `gl.rs` | `GlBackend`: the `glow` implementation. One program, BGRA to RGBA in the fragment shader, premultiplied source-over, no window system code. |
| `compositor.rs` | the presenter API: a `Frame` is texture uploads by `TextureKey` plus `Draw`s (quad, transform through its corners, opacity, source rectangle, clip). `Compositor::render` creates textures on demand and issues the calls. |
| `plan.rs`, `window.rs` | the window canvas as a frame: dirty rectangle to upload plan, one opaque quad at the content origin over the background colour. |
| `egl.rs` (Android) | raw EGL: display, ES 3 context that outlives the surface, window surface per `ANativeWindow`. |
| `engine.rs` (Android) | the present thread's presenter: GPU frame, CPU fallback, retries, counters. |
| `scene.rs`, `ui.rs`, `patch.rs` | Select visible layers, track window damage and plan CPU patches. |
| `tile_cache.rs`, `array_backend.rs`, `exec.rs` | Allocate texture slots, upload updated tiles and draw the visible quads. |
| `host.rs`, `desktop.rs` | Desktop presentation. |

## Texture storage and updates

Each slot in the GL texture array holds one 256 × 256 RGBA tile (256 KiB).
The default limit is 48 MiB. `RH_GPU_TILE_MB` or the Android property
`debug.rabbithole.gpu_tile_mb` overrides the limit. A frame whose visible
tiles exceed the limit falls back to CPU composition.

On Android a scene starts with at most 96 slots if the visible tiles
and prefetch allowance fit. A larger scene grows the array to the
configured limit. The array keeps its size while scrolling. When a
canvas-only frame is presented three seconds or more after the last tiled
frame, the array shrinks to a single slice. Resizing invalidates every
cached slot, including tiles whose content generation has stayed the same.

The presenter compares the parts of the window texture that the GPU
samples. A stationary embedded frame only needs another upload if its
pixels change. A new or moved patch always gets its pixels refreshed.
The tile cache can also replay partial changes when it has a continuous
history from the previous generation. Otherwise it uploads the full tile.

## Counters

Present thread, per presented frame, in the `ui_split` part of the
`rh-scroll` line (`debug.rabbithole.scrollstats`): `upres` CPU time of the
whole present (both paths), `ucopy` the CPU path's pixel copy or the GPU
path's upload and draw submission, `upost`/`upostcpu` unlock-and-post or
swap (wall and CPU), `winbytes` bytes swizzled or uploaded, `gpufb` GPU
presents that failed and fell back.
