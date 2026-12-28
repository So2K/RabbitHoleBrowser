# This fork: what works and what is open

A fork of [i234dev/RabbitHoleBrowser](https://github.com/i234dev/RabbitHoleBrowser)
that tries to make the Windows build a browser for every day: light, quick to
scroll and close to Chrome in how pages look. Everything the original had up to
0.2.83 (387bb06a) was merged on 2026-12-28. Take anything from here, or carry
on: the known problems below are the to-do list. They were seen before that
merge, and not all were tried again after it.

Development and checks were on one Windows 11 PC. The code for Linux, macOS
and Android was kept but not run after these changes.

## Added here

- The window is drawn by Direct3D 11 (`app/src/gui/sheet.rs`,
  `app/src/gui/screen/`), with six themes, motion in step with the display and
  its own window output. Text is smoothed in grey only.
- WebGL: a rewritten software renderer and, when ANGLE's libraries are next to
  the program, the graphics card in a sandboxed process of its own
  ([webgl.md](webgl.md)).
- H.264 on Windows in a sandboxed process per stream
  ([multiprocess.md](multiprocess.md#utility-processes)).
- Dedicated workers on threads of their own; storage written behind the page.
- A WebGL canvas out of sight does not hand over its pictures until it comes near.
- Wider painted margins on the desktop, so quick scrolling shows fewer holes.
- A spare renderer process waits for the next site.
- Built-in ad rules and SponsorBlock, a downloads panel, dark scheme.

## Known problems

Speed:

- Dragging Yandex Maps gives a frame about every 120 to 130 ms (264 ms with the
  software renderer). What is left is JavaScript: calls into WebGL go by name
  and return an object each, and the garbage collector runs often.
- Google Maps can stop for about a second after a zoom. The cause is not known;
  a sampling profile showed only scattered JavaScript work.
- Time from Enter to the first picture is long on heavy pages. Style and layout
  of one page took 400 to 460 ms. `timed-open URL SECONDS` in `ui-session`
  measures it; the gain of the spare process has not been measured.
- A 3,000-line file on github.com blocks its page for four seconds or more, and
  the file tree does not appear.
- Downdetector froze for seconds in real use. Automated runs get a bot check
  there, so it was not measured.

Pages:

- An input with `width: 100%` in a shrink-to-fit flex box is narrower than in
  Chrome (GitHub's "Go to file").
- Some images of apple.com do not load (26 of 51 in one run).
- A blank band can show at the edge while scrolling Google's results, and the
  right column of the results can be empty.
- A PDF is downloaded, not shown. [hayro](https://github.com/LaurenzV/hayro) was
  the plan.
- One large site kept 1.1 GB in its renderer.

Storage: `localStorage` and IndexedDB are written after the page was told
"done". A crash or a full disk can lose the last writes, and the page does not
learn of it.

Left out of the merge: the original's own changes to its software WebGL
renderer (this fork has another one) and the step-only redraw of the loading
line on Android.

WebGL on the graphics card: no antialiasing, a lost context is not restored,
and frames come back over a pipe where shared memory would do.

## Building on Windows

`cargo build --release -p rabbithole` with the MSVC toolchain (Rust, Visual C++
build tools, CMake; set `AWS_LC_SYS_PREBUILT_NASM=1` if NASM is missing). For WebGL on the graphics card
copy `libEGL.dll` and `libGLESv2.dll` from a Chromium build (they are not in
this repository) next to `rabbithole.exe`; without them WebGL is drawn in
software. `RH_GL=0` turns the graphics card off for WebGL, `RH_GPU=0` for the
window.

Tests: `cargo test -p <crate>`. The tests that need ANGLE pass over themselves
unless `RH_ANGLE` (crate `rabbithole-angle`) and `RH_IPC_TEST_ANGLE` (program)
name the folder with the libraries. Set `RH_AUDIO=null` to keep tests silent.
