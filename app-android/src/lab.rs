//! Android APK modes. The lab starts an on-device HTTP fixture.
//! The browser and preview start with isolated renderers by default.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::unix::net::UnixStream;
use std::sync::OnceLock;
use std::time::Duration;

use crate::gui::ipc::transport::{Channel, MAX_FDS, MAX_PAYLOAD};

mod http;

const LAB_MODE: Option<&str> = option_env!("RH_ANDROID_LAB");
const PREVIEW_MODE: Option<&str> = option_env!("RH_ANDROID_PREVIEW");
const _: () = assert!(
    LAB_MODE.is_none() || PREVIEW_MODE.is_none(),
    "RH_ANDROID_LAB and RH_ANDROID_PREVIEW are mutually exclusive"
);
static URL: OnceLock<String> = OnceLock::new();
static PORT: OnceLock<u16> = OnceLock::new();
// Only android_main in the regular browser initializes this. An isolated
// service has a separate address space and never reads the app preference.
static IN_PROCESS: OnceLock<bool> = OnceLock::new();

pub fn regular() -> bool {
    LAB_MODE.is_none() && PREVIEW_MODE.is_none()
}

pub fn configure_browser() {
    if regular() {
        IN_PROCESS.get_or_init(crate::gui::android::allow_in_process_content);
    }
}

pub fn isolated() -> bool {
    LAB_MODE != Some("threads") && PREVIEW_MODE != Some("threads") && !IN_PROCESS.get().copied().unwrap_or(false)
}

pub fn isolated_browser() -> bool {
    isolated() && !enabled()
}

/// Whether to run the fixture and show the lab controls.
pub fn enabled() -> bool {
    matches!(LAB_MODE, Some("isolated" | "threads"))
}

pub fn preview() -> bool {
    preview_mode().is_some()
}

pub(crate) fn preview_mode() -> Option<&'static str> {
    PREVIEW_MODE.filter(|mode| matches!(*mode, "isolated" | "threads"))
}

pub fn url() -> Option<&'static str> {
    URL.get().map(String::as_str)
}
pub fn port() -> Option<u16> {
    PORT.get().copied()
}

pub fn fixture(url: &rabbithole_net::Url) -> bool {
    url.scheme == "http"
        && url.port.is_some()
        && url.port == port()
        && matches!(url.host.as_str(), "127.0.0.1" | "127.0.0.2")
}

fn localhost(port: u16) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, port).into()
}

pub fn initial_urls() -> io::Result<Vec<String>> {
    if !enabled() {
        return Ok(Vec::new());
    }
    if isolated() {
        check_transport()?;
        check_shared_images()?;
    }
    let address = http::listen()?;
    let page = format!("http://{address}/");
    log::info!(
        "lab app pid={} mode={} network control OK port={} bytes={}",
        std::process::id(),
        LAB_MODE.unwrap_or_default(),
        address.port(),
        http::PAGE.len()
    );
    let _ = PORT.set(address.port());
    let _ = URL.set(page.clone());
    Ok(vec![page])
}

/// Run before the renderer enables the engine's own direct-network ban.
/// A missing leaf by itself, a timeout and ECONNREFUSED never count.
/// If the app data directory is hidden, the browser must still read the
/// same marker both before the handoff and when it receives Sandbox.
pub fn check_denials(path: &str, port: u16) -> bool {
    if LAB_MODE != Some("isolated") {
        return false;
    }
    fn denied<T>(name: &str, result: io::Result<T>) -> bool {
        match result {
            Err(e) if matches!(e.raw_os_error(), Some(libc::EACCES | libc::EPERM)) => {
                log::info!("isolation direct {name} DENIED {e}");
                true
            }
            Err(e) => {
                log::error!("isolation direct {name} inconclusive: {e}");
                false
            }
            Ok(_) => {
                log::error!("isolation direct {name} unexpectedly allowed");
                false
            }
        }
    }
    let probe = std::path::Path::new(path);
    if !probe.is_absolute() || !probe.ends_with("dev.i234.rabbithole.lab/files/isolation-test.bin") {
        log::error!("isolation invalid private control path");
        return false;
    }
    let file = match std::fs::File::open(probe) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let Some(root) = probe.parent().and_then(|d| d.parent()) else { return false };
            let hidden = std::fs::metadata(root).err().and_then(|e| e.raw_os_error());
            log::info!("isolation direct private file {e}; app data directory errno={hidden:?}");
            matches!(hidden, Some(libc::ENOENT | libc::EACCES | libc::EPERM))
        }
        other => denied("private file", other),
    };
    let tcp = denied("loopback TCP", TcpStream::connect_timeout(&localhost(port), Duration::from_secs(2)));
    file && tcp
}

/// Exercise the platform's actual shared memory backend with a private test grant.
fn check_shared_images() -> io::Result<()> {
    use crate::gui::ipc::shm::{SharedBuffer, SnapshotBudget};
    use std::os::fd::AsRawFd;
    const SIZE: usize = 4096;
    let host = SharedBuffer::create_for_peer(SIZE)?;
    if SharedBuffer::map_readwrite(host.fd().try_clone_to_owned()?, 2 * SIZE).is_ok() {
        return Err(io::Error::other("incorrect grant size accepted"));
    }
    let mut peer = SharedBuffer::map_readwrite(host.fd().try_clone_to_owned()?, SIZE)?;
    // SAFETY: peer owns a live fd. Do not touch the mappings if this succeeds.
    if unsafe { libc::ftruncate(peer.fd().as_raw_fd(), 0) } == 0 {
        return Err(io::Error::other("shared image was resizable"));
    }
    let shrink = io::Error::last_os_error();
    peer.as_mut_slice_u32().fill(42);
    let budget = SnapshotBudget::new(SIZE);
    if host.snapshot(SIZE, &SnapshotBudget::new(SIZE - 1)).is_some() || host.snapshot(SIZE + 4, &budget).is_some() {
        return Err(io::Error::other("snapshot size limit bypassed"));
    }
    let copy = host.snapshot(SIZE, &budget).ok_or_else(|| io::Error::other("no private snapshot"))?;
    peer.as_mut_slice_u32().fill(9);
    if copy.as_slice_u32() != [42; SIZE / 4] || host.snapshot(SIZE, &budget).is_some() {
        return Err(io::Error::other("snapshot changed or duplicated"));
    }
    drop(copy);
    if !host.snapshot(SIZE, &budget).is_some_and(|s| s.as_slice_u32() == [9; SIZE / 4]) {
        return Err(io::Error::other("released snapshot could not be reused"));
    }
    log::info!("lab shared memory OK size snapshot reuse budget; shrink refused: {shrink}");
    Ok(())
}

/// Keep malformed traffic off the real tab channel. These checks exercise
/// the actual Android socket implementation, including descriptor ownership.
fn check_transport() -> io::Result<()> {
    use std::os::fd::{AsFd, AsRawFd};
    for (header, expected) in [
        (&[0xff, 0xff, 0xff, 0xff, 1][..], io::ErrorKind::InvalidData),
        (&[1, 0, 0, 0, 1][..], io::ErrorKind::UnexpectedEof),
    ] {
        let (mut tx, rx) = UnixStream::pair()?;
        tx.write_all(header)?;
        drop(tx);
        if !matches!(Channel::from_stream(rx)?.recv(), Err(e) if e.kind() == expected) {
            return Err(io::Error::other("invalid IPC header accepted"));
        }
    }
    let (tx, rx) = Channel::pair()?;
    let (a, mut b) = UnixStream::pair()?;
    b.set_read_timeout(Some(Duration::from_secs(1)))?;
    if tx.send(1, &[], &[a.as_fd(); MAX_FDS + 1]).is_ok() {
        return Err(io::Error::other("oversize descriptor list accepted"));
    }
    tx.send(1, b"probe", &[a.as_fd()])?;
    drop(a);
    drop(tx);
    let msg = rx.recv()?.ok_or(io::ErrorKind::UnexpectedEof)?;
    if msg.payload != b"probe" || msg.fds.len() != 1 {
        return Err(io::Error::other("bad IPC round trip"));
    }
    // SAFETY: msg owns the live descriptor.
    let flags = unsafe { libc::fcntl(msg.fds[0].as_raw_fd(), libc::F_GETFD) };
    drop(msg);
    if flags < 0 || flags & libc::FD_CLOEXEC == 0 || b.read(&mut [0])? != 0 || rx.recv()?.is_some() {
        return Err(io::Error::other("descriptor cleanup failed"));
    }
    log::info!("lab IPC checks OK payload_limit={MAX_PAYLOAD} fd_limit={MAX_FDS} truncation CLOEXEC EOF");
    Ok(())
}
