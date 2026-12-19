# GPU presenter (experimental)

Android only for now, off by default. The software rasterizer still produces
every pixel; the window canvas is uploaded as an OpenGL ES 3 texture and drawn
as one quad, instead of being swizzled into the `ANativeWindow` buffer by the
CPU (`android_present.rs`).

## Switching it on

- Settings page, "GPU compositing (experimental)" (Android). Turning it off applies at
  once; turning it on applies when the browser comes back from the background
  (or restarts): a window the CPU path has locked cannot be given to EGL.
- `debug.rabbithole.gpu` = `0` or `1` (Android property) or `RH_GPU=0|1`: an
  explicit value wins over the setting. Both are read once per process.
- Forced failures for testing, read about once a second:
  `debug.rabbithole.gpu_fail` = `init`, `swap` or `ctx` (or `RH_GPU_FAIL`).
- Measurements: the existing `debug.rabbithole.scrollstats` lines carry the
  present counters of both paths (see below).

## Threads and lifecycle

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

## Extending it (tiles and layers)

Add textures with new `TextureKey`s (`FIRST_FREE_KEY` and above), put their
pixels in `Frame::uploads` (a sub-rectangle of a texture is allowed once the
texture exists; the first upload of a key must cover all of it), and list the
quads in `Frame::draws` in paint order. Corners can be any quad (rotation,
scale), `opacity` multiplies a premultiplied texture, `smooth` selects
bilinear filtering, `clip` is a scissor rectangle in device pixels. Use
`Compositor::retain` to drop textures that left the window. The GL code does
not need to change.

## Counters

Present thread, per presented frame, in the `ui_split` part of the
`rh-scroll` line (`debug.rabbithole.scrollstats`): `upres` CPU time of the
whole present (both paths), `ucopy` the CPU path's pixel copy or the GPU
path's upload and draw submission, `upost`/`upostcpu` unlock-and-post or
swap (wall and CPU), `winbytes` bytes swizzled or uploaded, `gpufb` GPU
presents that failed and fell back.
