//! One coded AV1 packet may take several display intervals to decode.
//! Keep presenting already decoded pictures while that packet is in flight.
use super::VideoFrame;
use std::collections::VecDeque;
use std::sync::Arc;
use crate::video::VideoDecoder;
use std::sync::mpsc::{sync_channel, Receiver, RecvTimeoutError, SyncSender};
use std::time::Duration;

type Decoder = Box<dyn VideoDecoder>;
type Job = (Decoder, Arc<[u8]>, f64);
type Output = (Decoder, Vec<VideoFrame>);

pub(super) struct Worker {
    send: SyncSender<Job>,
    done: Receiver<Output>,
}

impl Worker {
    pub(super) fn new() -> Option<Self> {
        // Both rendezvous channels have zero capacity. A flush or a seek
        // never has to work through a second queue of compressed samples.
        let (send, input) = sync_channel::<Job>(0);
        let (output, done) = sync_channel(0);
        std::thread::Builder::new().name("rh-av1".into()).spawn(move || {
            while let Ok((mut decoder, data, pts)) = input.recv() {
                let frames = decoder.decode(&data, pts);
                if output.send((decoder, frames)).is_err() {
                    break;
                }
            }
        }).ok()?;
        Some(Self { send, done })
    }

    pub(super) fn decode(&self, decoder: Decoder, data: Arc<[u8]>, pts: f64, mut present: impl FnMut()) -> Option<Output> {
        self.send.send((decoder, data, pts)).ok()?;
        loop {
            match self.done.recv_timeout(Duration::from_millis(4)) {
                Ok(result) => return Some(result),
                Err(RecvTimeoutError::Timeout) => present(),
                Err(RecvTimeoutError::Disconnected) => return None,
            }
        }
    }
}

/// Extend the queue only if a packet took longer than the three
/// intervals available behind the current picture. Bound the extension
/// by the largest picture already queued, including resolution changes.
pub(super) fn lookahead(queue: &VecDeque<VideoFrame>, peak: Duration) -> usize {
    let (Some(first), Some(next)) = (queue.front(), queue.get(1)) else { return 4 };
    let interval = next.pts - first.pts;
    if interval <= 0.0 || peak.as_secs_f64() <= interval * 3.0 {
        return 4;
    }
    let largest = queue.iter().map(|frame| frame.rgba.len()).max().unwrap_or(0);
    ((12 * 1024 * 1024) / largest.max(1)).clamp(4, 8)
}

#[test]
fn bursts_can_extend_only_a_small_picture_queue() {
    fn picture(pts: f64, w: u32, h: u32) -> VideoFrame {
        VideoFrame { pts, width: w, height: h, rgba: Arc::new(vec![0; (w * h * 4) as usize]), timing: None }
    }
    let slow = Duration::from_millis(220);
    let mut queue = VecDeque::from([picture(0.0, 460, 816), picture(0.04, 460, 816)]);
    assert_eq!(lookahead(&queue, Duration::from_millis(50)), 4);
    assert_eq!(lookahead(&queue, slow), 8);
    queue.push_back(picture(0.08, 1024, 512));
    assert_eq!(lookahead(&queue, slow), 6);
    queue.push_back(picture(0.12, 1280, 720));
    assert_eq!(lookahead(&queue, slow), 4);
}
