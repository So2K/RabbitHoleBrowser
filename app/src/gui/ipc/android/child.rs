//! Android renderer bootstrap. The winit thread queues a service bind and
//! returns immediately. The service receives the other end of the socket only
//! after Binder identifies its caller. The first protocol reply must be Sandbox.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, OwnedFd};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use jni::errors::ThrowRuntimeExAndDefault;
use jni::objects::{JClass, JObject, JString};
use jni::{jni_sig, jni_str, EnvUnowned, JValue};

use super::transport::Channel;
use crate::gui::{android::with_activity, crash_native, memlog};

pub(super) const SANDBOX: &str = "android:isolatedProcess";
static NEXT: AtomicU32 = AtomicU32::new(1);

/// Android starts the process asynchronously using a connection id
/// and may reuse a service slot before the previous tab's handle is dropped.
pub(super) struct Child {
    id: u32,
    ready: mpsc::Sender<()>,
}

impl Child {
    pub fn bind(end: OwnedFd, channel: &Arc<Channel>) -> io::Result<Self> {
        let port = crate::lab::port().ok_or_else(|| io::Error::other("isolation controls unavailable"))?;
        let id = NEXT
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1).filter(|id| *id <= i32::MAX as u32))
            .map_err(|_| io::Error::other("renderer IDs exhausted"))?;
        let (ready, wait) = mpsc::channel();
        let child = Self { id, ready };
        // Java borrows the raw descriptor only during this call. fromFd
        // duplicates it before scheduling anything on the main looper.
        let bound = with_activity(|env, activity| {
            env.call_method(
                activity,
                jni_str!("bindRenderer"),
                jni_sig!("(III)Z"),
                &[JValue::Int(id as i32), JValue::Int(end.as_raw_fd()), JValue::Int(port.into())],
            )?
            .z()
        });
        if bound != Some(true) {
            return Err(io::Error::other("isolated service binding failed"));
        }
        let channel = Arc::downgrade(channel);
        std::thread::Builder::new().name("rh-bind-timeout".into()).spawn(move || {
            if let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(Duration::from_secs(12)) {
                if let Some(channel) = channel.upgrade() {
                    log::error!("isolation id={id} timed out before Sandbox");
                    channel.shutdown();
                }
            }
        })?;
        Ok(child)
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn ready(&self) -> bool {
        if with_activity(|env, activity| {
            env.call_method(activity, jni_str!("rendererReady"), jni_sig!("(I)Z"), &[JValue::Int(self.id as i32)])?.z()
        }) != Some(true)
        {
            return false;
        }
        log::info!("isolation id={} Hello -> Sandbox verified", self.id);
        self.ready.send(()).is_ok()
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = with_activity(|env, activity| {
            env.call_method(activity, jni_str!("unbindRenderer"), jni_sig!("(I)V"), &[JValue::Int(self.id as i32)])
                .map(|_| ())
        });
    }
}

/// For diagnostics only. Never signal an Android process by pid.
pub(crate) fn os_pid(id: u32) -> Option<u32> {
    let pid = with_activity(|env, activity| {
        env.call_method(activity, jni_str!("rendererPid"), jni_sig!("(I)I"), &[JValue::Int(id as i32)])?.i()
    })?;
    (pid > 0).then_some(pid as u32)
}

/// Called on a Binder thread in the isolated service. Java retains ownership
/// of the received PFD and closes it on every return path.
#[no_mangle]
pub extern "system" fn Java_dev_i234_rabbithole_IsolatedRenderer_startNative<'l>(
    mut env: EnvUnowned<'l>,
    _class: JClass<'l>,
    fd: i32,
    id: i32,
    port: i32,
    path: JString<'l>,
) -> bool {
    env.with_env(|env| -> jni::errors::Result<bool> {
        if !crate::lab::isolated() || fd < 0 || !(1..=65535).contains(&port) {
            return Ok(false);
        }
        let path = crash_native::jstr(env, JObject::from(path));
        // SAFETY: the Java ParcelFileDescriptor remains live until we return.
        let Ok(socket) = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned() else { return Ok(false) };
        let Ok(channel) = Channel::from_owned_fd(socket) else { return Ok(false) };
        let started = std::thread::Builder::new().name("rh-isolated".into()).stack_size(8 << 20).spawn(move || {
            android_logger::init_once(
                android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("RabbitHole"),
            );
            let code = std::panic::catch_unwind(|| {
                // SAFETY: getuid has no preconditions.
                log::info!("isolation id={id} native pid={} uid={}", std::process::id(), unsafe { libc::getuid() });
                if !crate::lab::check_denials(&path, port as u16) {
                    log::error!("isolation id={id} permission check failed");
                    return super::renderer::EXIT_SANDBOX;
                }
                memlog::choose_allocator();
                super::renderer::run(channel)
            })
            .unwrap_or(3);
            log::info!("isolation id={id} renderer exiting code={code}");
            // The library has process-wide brokers and worker threads. A
            // subsequent bind must get a fresh isolated process.
            std::process::exit(code);
        });
        Ok(started.is_ok())
    })
    .resolve::<ThrowRuntimeExAndDefault>()
}
