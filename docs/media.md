# Media codec support

RabbitHole uses software decoders for VP9 and AV1. Standard builds
use the operating system for H.264 and ship without an H.264 decoder.

## Video

| Codec | Windows | macOS | Android | Linux |
|-------|---------|-------|---------|-------|
| AV1 | rav1d (software) | rav1d | rav1d | rav1d |
| VP9 | rusty_vp9 (software) | rusty_vp9 | rusty_vp9 | rusty_vp9 |
| VP8 | no | no | no | no |
| H.264 | Media Foundation decoder MFT (hardware where the driver offers it) | VideoToolbox | NDK `AMediaCodec`: in the content thread (thread control), in the browser process for isolated pages | no |

- H.264 is reported by `canPlayType` and `MediaSource.isTypeSupported` only
  when the platform decoder could be created at run time (a probe runs once
  per process). Without it, `avc1` is answered as unsupported.
- In the regular Android APK and isolated Preview the renderer never probes
  or opens `AMediaCodec`. The browser process probes once and passes the
  result at start-up; the renderer answers `canPlayType` and
  `isTypeSupported` from it. It demuxes as before and sends each access
  unit to the browser, which decodes it and returns the visible picture as
  compact YUV for the renderer to convert (see "H.264 across processes" in
  [the multiprocess notes](multiprocess.md)). The thread control keeps the
  in-process decoder. See [the Android checks](android-preview.md).
- In the Windows multiprocess build, Win32k lockdown keeps Media Foundation
  out of the renderer, and the browser does not relax that sandbox. H.264 is
  decoded in a separate sandboxed process instead, one per stream, over the
  same messages Android uses (see "H.264 across processes" in
  [the multiprocess notes](multiprocess.md)). The platform AAC fallback is
  still unavailable there; the software audio decoders are used.
- Video without sound may start by itself (the `silent_autoplay` setting, on
  by default on Windows). Sound needs a click or a key press first: a page that
  unmutes a video that started by itself, without either, pauses it.
- `canPlayType` reports VP9 and AV1 as playable. The player may defer a
  typed WebM source in favor of a later native H.264 source. If that source
  fails to open, the deferred source remains available. A direct file's
  video decoder must initialize before a video element accepts its metadata.
  An audio element can still play a supported soundtrack on its own.
- `MediaSource.isTypeSupported` rejects VP8. It hides VP9 and AV1 where H.264 decodes
  natively, so adaptive players choose the hardware stream. An already
  selected VP9 or AV1 track still decodes. The `RH_VIDEO_CODECS=all`
  environment variable (desktop only) keeps them advertised to MSE.
- Decoded pictures are converted to RGBA on the CPU (NV12 / I420 input) and
  cropped to the visible size given by the SPS.
- Media Source Extensions: a later initialization segment that changes the
  codec configuration (for example an adaptive resolution switch) drains the
  decoder and builds a new one.
- Android: the decoder output is read from byte buffers. NV12 and I420
  layouts are converted. Frames in other vendor-specific layouts are skipped
  and logged once to logcat (tag `RabbitHoleMedia`). The tested devices (two
  Exynos phones, Android 9 and 11) report NV12.
- Linux: no H.264 decoder. A run-time binding to a system libavcodec was
  considered and not implemented.

## Windows AVC experiment

The optional `lab-h264` Cargo feature is for controlled test clips. The
Windows release build excludes it. Even in a build with the feature, the
browser must be launched with `RH_H264_LAB=1`. Only a Windows renderer that
has verified its sandbox may opt in, and Media Foundation has priority.
The browser process and thread mode never select the experimental decoder.
The experiment leaves VP9 and AV1 available to adaptive players.

The experiment uses `rust_h264` 0.6.1 (MIT OR Apache-2.0) with its `std`
feature. It accepts a subset of progressive 8-bit 4:2:0 AVC in MP4,
Baseline, Main or High through level 4.2, with one parameter-set pair.
The coded size is limited to 1920 × 1088, configuration to 4 KiB and
each sample to 2 MiB and 64 NAL units. In-band parameter changes are
rejected. A new Media Source Extensions initialization segment can change
the configuration. Malformed samples stop decoding.

Run these checks on Windows x64 MSVC from the workspace root. The browser
tests set the switch only for the test processes that need it.

```sh
cargo test --locked --profile ci -p rabbithole-media --features lab-h264 --lib
cargo test --locked --profile ci -p rabbithole --features lab-h264 --test windows_renderer -- --test-threads=1
cargo test --locked --profile ci -p rabbithole --features lab-h264 --test isolated_frames -- desktop_protected_renderer_ --test-threads=1
cargo test --locked --profile ci -p rabbithole --features lab-h264 --bin rabbithole -- renderer_denied_profile_file_network_and_child_process --test-threads=1
```

The tests exercise the clips in `crates/media/tests/fixtures` on loopback.
The embedded playback checks compare renderer process IDs and sandbox
reports, check cookies and storage, sample pixels from the browser's
composited output and verify removal of the video surface. Standard builds
exercise VP9 and AV1. The Windows experiment adds AVC file playback and a
Media Source Extensions stream with B-frames. A separate test checks that
the child cannot read a private file, open a direct connection or start a
second process. These tests do not measure performance or sound quality.

Review decoder safety, distribution conditions and broader stream support
before considering general use. Keep the production sandbox intact.

## Playback order and seeks

For progressive MP4, the packet timestamp from the file reader is the
decode time. The player combines the sample duration table (`stts`)
and composition offsets (`ctts`) in the selected video track. It applies
the first non-empty edit's media time as the origin. A decoder still
receives packets in file order. Each decoded picture carries its own
presentation time so that a later reference picture can be displayed
after the B-frames that depend on it. The player keeps one entry per
composition run. It does not expand runs into a table of every sample.

For a direct MP4 whose video codec the file reader leaves unknown, the
player checks the selected track's sample description (`stsd`). A single
clear `av01` entry with dimensions and a version 1 `av1C` record selects
the existing AV1 decoder. The lookup shares the metadata scan above.
It leaves known codecs and protected entries alone.

When a sync sample table (`stss`) is present, the player maps its
one-based sample numbers to timestamps using the same duration table.
It seeks the reader to a sync sample at or before the requested position.
Audio and video use the requested time to discard lead-in data. When
a seek wakes a decoder that was waiting for input, the first packet of
the new generation survives the decoder flush. A late audio packet or
end-of-input signal from the old position cannot advance the new file
clock. The player keeps the last picture before the target until it
knows whether the picture covers the requested time.

The clock waits for the first picture after opening a direct video or
seeking. This also covers silent files with metadata at the end. During
playback, a full audio queue can release the clock if the video decoder
still needs input. When paused, the reader instead looks ahead for the
picture and holds compressed audio in order for resumption. It stops
reading once it has held 1 MiB or 1,024 packets. A new seek clears them.

A direct AV1 stream can contain several reference pictures in one
packet. The player can present queued pictures on time while a worker
decodes that packet. If a decode takes more than three frame intervals,
the player can increase the normal four-picture queue to eight. Growth
is limited to 12 MiB based on the largest picture in the queue.

For WebM with a video cue index already in the download buffer, seeking
can start in the cluster containing the preceding video keyframe. The
index must start at zero and use the same time base as the track. The
player falls back to the file reader's regular seek if it cannot verify
those conditions. Fragmented MP4 and Media Source Extensions have separate
timing paths.

## Presentation

- A video gets its own compositor layer when its picture can be placed with
  a rectangular clip. New pictures then reach the window without being copied
  into the page and without repainting it. `about:media` shows the layer rate
  and, when a video cannot be a layer, the reason.
- Videos inside iframes (same-origin, cross-origin and nested) get layers
  too, provided the frame is drawn at its own size with nothing painted over
  the video and the video is not cut by the frame's edge. Otherwise the video
  falls back to copying each picture into the frame, which rasterizes the
  frame again and repaints the page. Known fallbacks: scaled or transformed
  iframes, a video partly hidden by the frame's edge or an overflow clip of
  the page, and ink painted over the video.
- A `backdrop-filter` box inside the video's rectangle (a player's control
  bar) keeps the layer: its filter is applied to each new picture when the
  layer is composited. Boxes that reach outside the video, use `url()` or
  `drop-shadow()`, sit in an opacity group or under a rotation fall back.
- The browser's focus ring is drawn only for keyboard focus
  (`:focus-visible`) and never around a focused iframe, so tapping a
  player's controls keeps the layer.
- `about:media` counts the reasons a video could not be a layer in each
  ten-second window.
- When a video loses its layer, the page copy of its picture is refreshed at
  the next paint.
- A media element that stays out of the document for 10 s releases its
  player and platform decoder. Inserting or playing it again loads it from
  where it stopped. A Media Source Extensions element released this way does
  not resume unless the page attaches a source again.
- `about:media` lists the open decoders with how long each has been open.

## Autoplay

A video does not start on its own. It starts when the user taps it (or its
play button), when the page calls `play()` inside that tap's transient
activation, or when the site is allowed. The page menu entry "Video autoplay"
allows or blocks the current site; the choice is stored in the profile and
passed to the content worker. While a video is blocked a play button is
drawn over it. Pressing the button starts the video without following a link
that encloses the video, and the press is shown at once. Which element is
"on top" of the button is judged by its opacity at the tapped point, so a
transparent overlay does not take the tap. Up to 32 play buttons in view are
listed for the agent and for tests.

A muted video (or one without an audio track) that is scrolled far from the
viewport, or sits in a background tab, is paused underneath after 500 ms: the
element still reports that it is playing and fires no events. It resumes when
it is near the viewport again or the tab is shown. A video fed by a
MediaSource, or one with sound, is never parked. A paused video keeps one
decoded picture.

`RH_AUTOPLAY=1` (environment) lets video start without a tap, for headless
runs and tests.

## Playback quality counters

- `getVideoPlaybackQuality()` reports what the player did with the pictures
  it decoded: `totalVideoFrames` is the pictures put up for the page
  (`shown`) plus the pictures the player skipped as late (`dropped`), and
  `droppedVideoFrames` is only the latter. A picture that reached the page
  or a video layer counts as presented even when the page then replaced it
  before painting it: when the page's copy path cannot keep up (for example
  8 of 24 pictures per second painted), those pictures are not reported as
  dropped. Adaptive players step their quality down on the dropped ratio, so
  reporting page-side overwrites as drops would lower the quality of a
  stream the decoder handles. `about:media` shows the overwritten-unread
  count separately.
- A slow decoder shows up as fewer pictures, not as drops: pictures that
  arrive late are presented late, and only pictures superseded by a later
  due picture are dropped. `corruptedVideoFrames` is always 0.
- `navigator.mediaCapabilities.decodingInfo()` answers `supported`, `smooth`
  and `powerEfficient` alike from the codec check; it does not look at the
  frame size.

## Response bodies

- Streamed `fetch()` bodies are read through the network thread. Reads that
  the page issues one after another (media players that fetch segments part
  by part) are served within the same turn of the event loop when their data
  has already arrived (8 ms budget per turn), instead of one read per turn.
  On a page whose turns take a second or more, one read per turn starved
  segment-by-segment players: the first segment never reached
  `SourceBuffer.appendBuffer` and the video stayed black.

## Audio

| Codec | All platforms |
|-------|---------------|
| MP3, FLAC, Vorbis, ALAC, PCM, ADPCM | Symphonia |
| AAC-LC | Symphonia |
| HE-AAC (v1/v2) | Symphonia decodes the AAC-LC core only (no SBR/PS: half the sample rate and bandwidth) |
| Opus | libopus |

- Windows and Android have a platform AAC fallback (Media Foundation,
  `AMediaCodec`). It is used only for AAC streams Symphonia refuses. HE-AAC
  streams are accepted by Symphonia, so in practice they play as the AAC-LC
  core on every platform.
- The isolated Android renderer does not open the `AMediaCodec` fallback:
  AAC-LC and the LC core of HE-AAC play through Symphonia there, as in the
  thread control. An AAC stream Symphonia refuses is unsupported in that
  renderer.

## Audio output

| Platform | Output |
|----------|--------|
| Windows | WASAPI |
| macOS | AudioQueue |
| Linux | PulseAudio, else ALSA |
| Android | AAudio (`libaaudio.so`, loaded at run time) |

- Until the 0.2.66 development cycle Android had no audio output: every
  media element played silently.
- `about:media` lists the audio output (backend, rate, channels, frames
  written and underruns in the last ten seconds) and the audio decoders in
  use.

## Validation (0.2.65 development, 2026-12-09)

- Unit and fixture tests in `crates/media` (`green-h264-frag.mp4` 64x48
  baseline, `blue-h264-bframes-frag.mp4` 66x42 High profile with B-frames)
  run against the real decoder on hosts that have one. They passed in CI on
  Windows (Media Foundation) and on an M5 Mac (VideoToolbox). On Linux they
  are skipped.
- macOS, M5, release build: 2.12 ms per frame for decode plus RGBA conversion
  of a 1280x720 Main profile clip (180 frames).
- On Android before default isolation, local test pages (generated
  640x360 High and 1280x720 Main
  clips, progressive MP4 and MSE fragmented MP4) played with moving pictures
  and no dropped frames on a Galaxy A50 (Android 11) and a Galaxy S8
  (Android 9). The APK grew by about 20 KiB.
