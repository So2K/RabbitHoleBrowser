//! The H.264 decoder process. Win32k lockdown keeps Media Foundation out of
//! the renderers, so a stream's decoder runs in a child of its own: the
//! same empty LPAC, filtered token and one-process job as a renderer, no
//! dynamic code and a memory ceiling, but USER32 may load. It gets nothing
//! but the pipe to the browser. One process serves one stream and ends with
//! it; a crash in the system decoder ends that video only.
//!
//! The browser ([`Platform`]) feeds it for the broker ([`super::avc`]) and
//! checks every picture before it goes on to the renderer.

use super::avc::{AvcBackend, AvcPlatform};
use super::child::{self, Child};
use super::protocol::avc::{picture_len, MAX_CONFIG, MAX_UNIT};
use super::protocol::AvcPicture;
use super::transport::Channel;
use rabbithole_engine::script::android_avc::{self, BrowserDecoder, YuvPicture};
use std::io;
use std::process::{Command, ExitCode};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

// Transport kinds of this pipe only.
const OPEN: u8 = 80;
const READY: u8 = 81;
const DECODE: u8 = 82;
const END: u8 = 83;
const FLUSH: u8 = 84;
const PICTURE: u8 = 85;
const DONE: u8 = 86;

/// Bytes before the pixels of a picture message.
const HEADER: usize = 8 + 4 + 4 + 1 + 1;
const START_TIMEOUT: Duration = Duration::from_secs(6);
const DECODE_TIMEOUT: Duration = Duration::from_secs(4);
/// For all the pictures of one answer.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(8);
/// Pixels of one answer: more than the 16 reference pictures of the largest
/// stream a decoder may hold back until the end.
const MAX_ANSWER_BYTES: usize = 256 << 20;

fn pack(p: &YuvPicture) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER + p.data.len());
    out.extend(p.pts_us.to_le_bytes());
    out.extend(p.width.to_le_bytes());
    out.extend(p.height.to_le_bytes());
    out.push(p.matrix);
    out.push(u8::from(p.full_range) | u8::from(p.planar) << 1);
    out.extend_from_slice(&p.data);
    out
}

fn unpack(mut bytes: Vec<u8>) -> Option<AvcPicture> {
    let head: [u8; HEADER] = bytes.get(..HEADER)?.try_into().ok()?;
    let word = |at: usize| u32::from_le_bytes(head[at..at + 4].try_into().expect("four bytes"));
    let (width, height, matrix, flags) = (word(8), word(12), head[16], head[17]);
    if picture_len(width, height)? != bytes.len() - HEADER || matrix > 2 || flags > 3 {
        return None;
    }
    bytes.drain(..HEADER);
    Some(AvcPicture {
        pts_us: i64::from_le_bytes(head[..8].try_into().expect("eight bytes")),
        width, height, planar: flags & 2 != 0, matrix, full_range: flags & 1 != 0, data: bytes,
    })
}

// ------------------------------------------------------------- the browser

pub(crate) struct Platform;

impl AvcPlatform for Platform {
    fn size(&self, config: &[u8]) -> Option<(u32, u32)> {
        android_avc::config_size(config)
    }

    fn open(&self, config: &[u8]) -> Option<Box<dyn AvcBackend>> {
        match Process::start(config) {
            Ok(process) => Some(Box::new(process)),
            Err(e) => {
                eprintln!("rabbithole: no H.264 decoder: {e}");
                None
            }
        }
    }
}

enum Answer {
    /// Open, or the step that failed.
    Ready(Result<(), String>),
    Picture(AvcPicture),
    Done(bool),
}

struct Process {
    channel: Arc<Channel>,
    answers: Receiver<Answer>,
    /// It broke the protocol or did not answer in time.
    failed: bool,
    // (Ends the process when dropped, after the pipe was shut.)
    _child: Child,
}

fn decoder_command() -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg("--avc-decoder");
    #[cfg(test)]
    {
        command.args(["gui::ipc::avc_process::tests::decoder_entry", "--exact", "--nocapture", "--test-threads=1"]);
        command.env("RH_IPC_TEST_AVC_DECODER", "1");
    }
    Ok(command)
}

impl Process {
    fn start(config: &[u8]) -> io::Result<Process> {
        if config.len() > MAX_CONFIG {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (channel, end) = Channel::pair_for_child()?;
        let channel = Arc::new(channel);
        let child = child::spawn_decoder(decoder_command()?, end)?;
        let (tx, answers) = sync_channel(2);
        let reader = channel.clone();
        std::thread::Builder::new().name("rabbithole-avc-pipe".into()).spawn(move || {
            while let Ok(Some(message)) = reader.recv() {
                let flag = message.payload.first() == Some(&1);
                let answer = match message.kind {
                    READY if flag => Answer::Ready(Ok(())),
                    READY => Answer::Ready(Err(String::from_utf8_lossy(message.payload.get(1..).unwrap_or_default()).chars().take(80).collect())),
                    DONE => Answer::Done(flag),
                    PICTURE => match unpack(message.payload) {
                        Some(picture) => Answer::Picture(picture),
                        None => break,
                    },
                    _ => break,
                };
                if !message.fds.is_empty() || tx.send(answer).is_err() {
                    break;
                }
            }
        })?;
        let process = Process { channel, answers, failed: false, _child: child };
        process.channel.send(OPEN, config, &[])?;
        match process.answers.recv_timeout(START_TIMEOUT) {
            Ok(Answer::Ready(Ok(()))) => Ok(process),
            Ok(Answer::Ready(Err(step))) => Err(io::Error::other(format!("the system decoder did not open: {step:?}"))),
            Ok(_) => Err(io::Error::other("the system decoder did not open")),
            Err(_) => Err(io::Error::other("the decoder process did not answer")),
        }
    }

    fn pictures(&mut self) -> Result<Vec<AvcPicture>, ()> {
        let mut pictures: Vec<AvcPicture> = Vec::new();
        let mut bytes = 0;
        let until = Instant::now() + ANSWER_TIMEOUT;
        loop {
            match self.answers.recv_timeout(DECODE_TIMEOUT.min(until.saturating_duration_since(Instant::now()))) {
                Ok(Answer::Picture(p)) if pictures.len() < 64 && bytes + p.data.len() <= MAX_ANSWER_BYTES => {
                    bytes += p.data.len();
                    pictures.push(p);
                }
                Ok(Answer::Done(true)) => return Ok(pictures),
                _ => {
                    // What still arrives belongs to no later question.
                    self.failed = true;
                    self.channel.shutdown();
                    return Err(());
                }
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.channel.shutdown();
    }
}

impl AvcBackend for Process {
    fn decode(&mut self, data: &[u8], pts_us: i64) -> Result<Vec<AvcPicture>, ()> {
        if self.failed {
            return Err(());
        }
        let mut unit = Vec::with_capacity(8 + data.len());
        unit.extend(pts_us.to_le_bytes());
        unit.extend_from_slice(data);
        self.channel.send(DECODE, &unit, &[]).map_err(|_| ())?;
        self.pictures()
    }

    fn end_of_stream(&mut self) -> Vec<AvcPicture> {
        if self.failed || self.channel.send(END, &[], &[]).is_err() {
            return Vec::new();
        }
        self.pictures().unwrap_or_default()
    }

    fn flush(&mut self) {
        let _ = self.channel.send(FLUSH, &[], &[]);
    }
}

// ------------------------------------------------------ the decoder process

pub(crate) fn main() -> ExitCode {
    ExitCode::from(run())
}

fn run() -> u8 {
    rabbithole_net::transport::forbid_direct_network();
    if child::check_decoder_sandbox().is_err() {
        return 4;
    }
    let Ok(channel) = child::inherited_channel() else { return 3 };
    let Ok(Some(open)) = channel.recv() else { return 3 };
    if open.kind != OPEN || !open.fds.is_empty() || open.payload.len() > MAX_CONFIG {
        return 3;
    }
    BrowserDecoder::enter_process();
    let decoder = BrowserDecoder::open(&open.payload);
    let mut ready = vec![u8::from(decoder.is_some())];
    if decoder.is_none() {
        ready.extend(BrowserDecoder::refusal().into_bytes());
    }
    if channel.send(READY, &ready, &[]).is_err() {
        return 3;
    }
    let Some(mut decoder) = decoder else { return 0 };
    while let Ok(Some(message)) = channel.recv() {
        let decoded = match message.kind {
            FLUSH => {
                decoder.flush();
                continue;
            }
            END => Ok(decoder.end_of_stream()),
            DECODE => {
                let Some((pts, data)) = message.payload.split_first_chunk::<8>().filter(|(_, d)| d.len() <= MAX_UNIT) else { return 3 };
                decoder.decode(data, i64::from_le_bytes(*pts))
            }
            _ => return 3,
        };
        let ok = decoded.is_ok();
        for picture in decoded.unwrap_or_default() {
            if channel.send(PICTURE, &pack(&picture), &[]).is_err() {
                return 0;
            }
        }
        if channel.send(DONE, &[u8::from(ok)], &[]).is_err() {
            return 0;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_entry() {
        if std::env::var("RH_IPC_TEST_AVC_DECODER").as_deref() == Ok("1") {
            std::process::exit(run().into());
        }
    }

    #[test]
    fn pictures_are_checked_when_they_arrive() {
        let p = YuvPicture { pts_us: -5, width: 3, height: 3, planar: false, matrix: 1, full_range: true, data: vec![7; picture_len(3, 3).unwrap()] };
        let good = unpack(pack(&p)).unwrap();
        assert_eq!((good.pts_us, good.width, good.height, good.matrix, good.full_range, good.planar), (-5, 3, 3, 1, true, false));
        assert_eq!(good.data, p.data);
        let mut short = pack(&p);
        short.pop();
        assert!(unpack(short).is_none());
        let mut huge = pack(&p);
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(unpack(huge).is_none());
        assert!(unpack(vec![0; HEADER - 1]).is_none());
    }

    /// The sandbox of the decoder process lets the system's decoder load.
    #[test]
    fn the_system_decoder_opens_in_its_sandbox() {
        if !android_avc::probe() {
            return;
        }
        // The avcC record of the 64 x 48 fixture.
        let config = [
            1, 0x42, 0xc0, 0x0a, 0xff, 0xe1, 0, 23, 0x67, 0x42, 0xc0, 0x0a, 0xd9, 0x04, 0x7b, 0x01, 0x10, 0x00, 0x00, 0x03, 0x00, 0x10,
            0x00, 0x00, 0x03, 0x01, 0x40, 0xf1, 0x22, 0x64, 0x80, 1, 0, 5, 0x68, 0xcb, 0x83, 0xcb, 0x20,
        ];
        let mut process = Process::start(&config).expect("the decoder opens");
        assert!(process.end_of_stream().is_empty());
        process.flush();
        assert!(process.end_of_stream().is_empty(), "it still answers");
    }

    #[test]
    fn a_bad_configuration_gives_no_decoder() {
        assert!(Platform.open(&[1, 2, 3]).is_none());
    }
}
