//! Durable replacement of a profile storage snapshot.

use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};

/// Write a sibling temporary file and replace the old snapshot only after
/// the writer and file sync both succeed.
pub fn atomic_write(path: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<()> {
    static NEXT_TEMPORARY: AtomicU64 = AtomicU64::new(0);

    let name = path.file_name().ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "missing storage file name"))?;
    let parent = path.parent().filter(|parent| !parent.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let (temporary, mut file) = loop {
        let sequence = NEXT_TEMPORARY.fetch_add(1, Ordering::Relaxed);
        let mut temporary = OsString::from(".");
        temporary.push(name);
        temporary.push(format!(".{}.{}.tmp", std::process::id(), sequence));
        let temporary = parent.join(temporary);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        match options.open(&temporary) {
            Ok(file) => break (temporary, file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };

    let saved = write(&mut file).and_then(|_| file.sync_all());
    drop(file);
    match saved.and_then(|_| fs::rename(&temporary, path)) {
        Ok(()) => {
            // Replacement has already committed. A directory that cannot
            // be synced must not turn a visible commit into a write error.
            #[cfg(unix)]
            let _ = File::open(parent).and_then(|directory| directory.sync_all());
            Ok(())
        }
        Err(error) => {
            let _ = fs::remove_file(temporary);
            Err(error)
        }
    }
}

type Writer = Box<dyn FnOnce(&mut File) -> io::Result<()> + Send>;

/// Snapshots waiting for the disk, newest per file, and the file being
/// written.
#[derive(Default)]
struct Behind {
    waiting: Vec<(PathBuf, Writer)>,
    writing: bool,
    running: bool,
}

static BEHIND: Mutex<Behind> = Mutex::new(Behind { waiting: Vec::new(), writing: false, running: false });
static CHANGED: Condvar = Condvar::new();

fn behind() -> std::sync::MutexGuard<'static, Behind> {
    BEHIND.lock().unwrap_or_else(|e| e.into_inner())
}

/// [`atomic_write`] on a thread of its own: syncing a file takes seconds
/// when other programs keep the disk busy, and a page must not wait for it.
/// A newer snapshot of the same file replaces one that is still waiting. A
/// crash can lose the last writes, never tear a file. [`flush`] waits.
pub fn write_behind(path: PathBuf, write: impl FnOnce(&mut File) -> io::Result<()> + Send + 'static) {
    let write: Writer = Box::new(write);
    let mut state = behind();
    match state.waiting.iter_mut().find(|(p, _)| *p == path) {
        Some(slot) => slot.1 = write,
        None => state.waiting.push((path, write)),
    }
    if state.running {
        return;
    }
    state.running = true;
    let started = std::thread::Builder::new().name("rabbithole-storage".into()).spawn(drain).is_ok();
    drop(state);
    if !started {
        drain();
    }
}

fn drain() {
    loop {
        let mut state = behind();
        if state.waiting.is_empty() {
            state.running = false;
            CHANGED.notify_all();
            return;
        }
        let (path, write) = state.waiting.remove(0);
        state.writing = true;
        drop(state);
        if let Err(error) = atomic_write(&path, write) {
            eprintln!("[storage] {}: {error}", path.display());
        }
        behind().writing = false;
        CHANGED.notify_all();
    }
}

/// Wait until everything given to [`write_behind`] is on the disk: before
/// the process ends, or before the files are read again.
pub fn flush() {
    let mut state = behind();
    while state.writing || !state.waiting.is_empty() {
        state = CHANGED.wait(state).unwrap_or_else(|e| e.into_inner());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn writes_behind_keep_the_newest_snapshot() {
        let dir = std::env::temp_dir().join(format!("rh-behind-storage-{}", std::process::id()));
        for i in 0..50u32 {
            write_behind(dir.join("a.dat"), move |f| f.write_all(i.to_string().as_bytes()));
            write_behind(dir.join("b.dat"), move |f| f.write_all((i * 2).to_string().as_bytes()));
        }
        flush();
        assert_eq!(fs::read(dir.join("a.dat")).unwrap(), b"49");
        assert_eq!(fs::read(dir.join("b.dat")).unwrap(), b"98");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn interrupted_snapshot_does_not_replace_the_previous_state() {
        let path = std::env::temp_dir().join(format!("rh-atomic-storage-{}", std::process::id()));
        let snapshot = path.join("profile.dat");
        atomic_write(&snapshot, |file| file.write_all(b"previous")).unwrap();
        let error = atomic_write(&snapshot, |file| {
            file.write_all(b"partial")?;
            Err(io::Error::other("interrupted writer"))
        }).unwrap_err();
        assert_eq!(error.to_string(), "interrupted writer");
        assert_eq!(fs::read(&snapshot).unwrap(), b"previous");
        assert_eq!(fs::read_dir(&path).unwrap().count(), 1);
        atomic_write(&snapshot, |file| file.write_all(b"complete")).unwrap();
        assert_eq!(fs::read(&snapshot).unwrap(), b"complete");
        fs::remove_file(snapshot).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
