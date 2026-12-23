//! Media playback for RabbitHole: audio output (one mixer thread per
//! process over WASAPI / PulseAudio / ALSA / CoreAudio or a null sink),
//! container demuxing, audio decoding (Symphonia for MP3 / AAC / FLAC /
//! Vorbis / PCM / ALAC, libopus for Opus) and the playback pipeline
//! behind `HTMLMediaElement` and Media Source Extensions.

pub mod audio;
pub mod decode;
pub mod demux;
pub mod mse;
pub mod oneshot;
pub mod perf;
pub mod player;
pub mod source;
pub mod video;
pub mod video_stats;
#[cfg(target_os = "android")]
mod android_codec;
/// H.264 decoded outside the renderer (Android and Windows).
#[cfg(any(target_os = "android", windows, test))]
pub mod android_avc;
#[cfg(target_os = "android")]
pub use android_codec::disable_avc_in_isolated_renderer;
#[cfg(windows)]
mod mf;
#[cfg(target_os = "macos")]
mod vt;
pub mod wav;

pub use audio::{stats as audio_stats, AudioOutput, AudioSink, AudioStats};
