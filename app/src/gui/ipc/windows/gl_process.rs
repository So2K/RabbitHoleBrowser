//! The graphics process: WebGL on the graphics card for one renderer.
//!
//! Graphics drivers are large and page data must not reach them inside the
//! browser, nor can they run under the renderer's Win32k lockdown. A child of
//! its own (the renderer's empty LPAC, filtered token and one-process job,
//! but USER32 may load) runs [`rabbithole_angle::Drawer`]. The browser starts
//! it at the renderer's first WebGL context and hands the renderer the other
//! end of its pipe; from then on the two talk without the browser. Neither
//! side may send the other handles. If it dies, the renderer's contexts are
//! lost and the browser goes on.

use super::child::{self, Child};
use super::transport::Channel;
use rabbithole_angle::{Drawer, LIBRARIES};
use rabbithole_engine::script::webgl::GlDrawer;
use std::io;
use std::os::windows::io::OwnedHandle;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, OnceLock};

// Transport kinds of this pipe only.
/// Orders that go on in the next message.
const PART: u8 = 90;
/// Orders, complete with the parts before.
const ORDERS: u8 = 91;
const ANSWER: u8 = 92;
const ANSWER_PART: u8 = 93;
const READY: u8 = 94;

/// Bytes of one message, and of all the parts of one.
const MESSAGE: usize = 8 << 20;
const MAX_WHOLE: usize = 1 << 30;
/// Messages that wait while the graphics card is busy.
const QUEUE: usize = 16;

fn send_whole(channel: &Channel, part: u8, last: u8, bytes: &[u8]) -> io::Result<()> {
    let mut rest = bytes;
    while rest.len() > MESSAGE {
        let (now, later) = rest.split_at(MESSAGE);
        channel.send(part, now, &[])?;
        rest = later;
    }
    channel.send(last, rest, &[])
}

/// The next complete message of kind `last`. `None`: the pipe is closed or
/// the other side broke the protocol.
fn receive_whole(channel: &Channel, part: u8, last: u8) -> Option<Vec<u8>> {
    let mut whole = Vec::new();
    loop {
        let message = channel.recv().ok()??;
        if !message.fds.is_empty() || whole.len() + message.payload.len() > MAX_WHOLE {
            return None;
        }
        if whole.is_empty() {
            whole = message.payload;
        } else {
            whole.extend_from_slice(&message.payload);
        }
        match message.kind {
            kind if kind == last => return Some(whole),
            kind if kind == part => {}
            _ => return None,
        }
    }
}

// ------------------------------------------------------------- the browser

fn folder() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(folder) = std::env::var_os("RH_IPC_TEST_ANGLE") {
        return Some(folder.into());
    }
    Some(std::env::current_exe().ok()?.parent()?.to_path_buf())
}

/// Whether pages may draw with the graphics card at all: `RH_GL=0` turns it
/// off, and without ANGLE's libraries the software renderer stays.
fn available() -> bool {
    static READABLE: OnceLock<bool> = OnceLock::new();
    std::env::var("RH_GL").as_deref() != Ok("0")
        && *READABLE.get_or_init(|| {
            let Some(folder) = folder() else { return false };
            let files = LIBRARIES.map(|name| folder.join(name));
            files.iter().all(|file| file.is_file())
                && files.iter().all(|file| {
                    let done = child::readable_in_sandbox(file);
                    if let Err(e) = &done {
                        eprintln!("rabbithole: the graphics process may not read {}: {e}", file.display());
                    }
                    done.is_ok()
                })
        })
}

fn command() -> io::Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    #[cfg(not(test))]
    command.arg("--graphics");
    #[cfg(test)]
    {
        command.args(["gui::ipc::gl_process::tests::graphics_entry", "--exact", "--nocapture", "--test-threads=1"]);
        command.env("RH_IPC_TEST_GRAPHICS", "1");
        if let Some(folder) = std::env::var_os("RH_IPC_TEST_ANGLE") {
            command.env("RH_IPC_TEST_ANGLE", folder);
        }
    }
    Ok(command)
}

/// Starts a graphics process. The handle is the end for the renderer.
pub(crate) fn start() -> io::Result<(Child, OwnedHandle)> {
    if !available() {
        return Err(io::ErrorKind::NotFound.into());
    }
    let (ours, end) = Channel::pipe()?;
    let child = child::spawn_graphics(command()?, end)?;
    Ok((child, ours))
}

// ------------------------------------------------------------ the renderer

/// The renderer's end of the pipe.
pub(crate) struct Remote {
    channel: Channel,
    /// Held from a question to its answer.
    turn: Mutex<()>,
}

impl Remote {
    /// Waits until the process is ready to draw.
    pub(crate) fn connect(end: OwnedHandle) -> Option<Arc<Remote>> {
        let channel = Channel::peer(end).ok()?;
        let ready = channel.recv().ok()??;
        if ready.kind != READY || ready.payload.first() != Some(&1) {
            eprintln!("rabbithole: no WebGL on the graphics card: {:?}", String::from_utf8_lossy(ready.payload.get(1..).unwrap_or_default()).chars().take(200).collect::<String>());
            return None;
        }
        Some(Arc::new(Remote { channel, turn: Mutex::new(()) }))
    }
}

impl Remote {
    /// Whether the process is gone.
    pub(crate) fn closed(&self) -> bool {
        self.channel.closed()
    }
}

impl GlDrawer for Remote {
    fn send(&self, orders: Vec<u8>) {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        // (A broken pipe shows at the next question.)
        let _ = send_whole(&self.channel, PART, ORDERS, &orders);
    }

    fn ask(&self, orders: Vec<u8>) -> Option<Vec<u8>> {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        send_whole(&self.channel, PART, ORDERS, &orders).ok()?;
        receive_whole(&self.channel, ANSWER_PART, ANSWER)
    }
}

// ----------------------------------------------------- the graphics process

pub(crate) fn main() -> ExitCode {
    ExitCode::from(run())
}

fn run() -> u8 {
    rabbithole_net::transport::forbid_direct_network();
    if child::check_graphics_sandbox().is_err() {
        return 4;
    }
    let Ok(channel) = child::inherited_pipe().and_then(Channel::peer) else { return 3 };
    let channel = Arc::new(channel);
    let opened = folder().ok_or_else(|| "no folder".to_owned()).and_then(|folder: PathBuf| open(&folder));
    let mut drawer = match opened {
        Ok((drawer, name)) => {
            if channel.send(READY, &[&[1], name.as_bytes()].concat(), &[]).is_err() {
                return 0;
            }
            drawer
        }
        Err(e) => {
            let _ = channel.send(READY, &[&[0], e.as_bytes()].concat(), &[]);
            return 0;
        }
    };
    // The page goes on recording while the card draws.
    let (tx, orders) = sync_channel(QUEUE);
    let reader = channel.clone();
    let reading = std::thread::Builder::new().name("rabbithole-graphics-pipe".into()).spawn(move || {
        while let Some(whole) = receive_whole(&reader, PART, ORDERS) {
            if tx.send(whole).is_err() {
                break;
            }
        }
    });
    if reading.is_err() {
        return 3;
    }
    while let Ok(whole) = orders.recv() {
        let mut open = true;
        let run = drawer.run(&whole, |answer| open &= send_whole(&channel, ANSWER_PART, ANSWER, &answer).is_ok());
        if !open {
            return 0;
        }
        if let Err(trouble) = run {
            return 10 + trouble as u8;
        }
    }
    0
}

fn open(folder: &Path) -> Result<(Drawer, String), String> {
    let mut drawer = Drawer::open(folder)?;
    let name = drawer.renderer().ok_or("no context")?;
    Ok((drawer, name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rabbithole_webgl::{Ask, Command as Gl, Init, Order, Recording};

    /// Not a test of its own: the child process of the tests below.
    #[test]
    fn graphics_entry() {
        if std::env::var_os("RH_IPC_TEST_GRAPHICS").is_some() {
            std::process::exit(i32::from(run()));
        }
    }

    #[test]
    fn a_sandboxed_process_draws_and_its_end_loses_the_contexts() {
        if !available() {
            eprintln!("skipped: no ANGLE");
            return;
        }
        let (child, end) = start().expect("the process starts");
        let remote = Remote::connect(end).expect("the graphics card opens in the sandbox");
        let mut orders = Recording::new(7);
        let (width, height) = (1800, 1300);
        orders.write(&Order::New(7, Init { width, height, version: 2, alpha: true, depth: true, stencil: false }));
        remote.send(orders.take());
        orders.write(&Order::Run(7, Gl::ClearColor([1., 0., 1., 1.]), 0));
        orders.write(&Order::Run(7, Gl::Clear(0x4000), 0));
        orders.write(&Order::Ask(7, Ask::Frame));
        // (More than one message long.)
        let frame = remote.ask(orders.take()).expect("a frame");
        assert_eq!(frame.len(), (width * height * 4) as usize);
        assert!(frame.chunks(4).all(|p| p == [255, 0, 255, 255]));
        drop(child);
        orders.write(&Order::Ask(7, Ask::Frame));
        assert!(remote.ask(orders.take()).is_none());
    }
}
