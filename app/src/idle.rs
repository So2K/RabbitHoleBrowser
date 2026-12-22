//! Command input for the windowless modes (`agent`, `mcp`) that notices
//! pauses: between commands nothing else runs, so memory freed by the last
//! page would stay with the process until the next one.
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::Duration;

/// Freed blocks go back to the OS after this pause (work of another thread).
const RETURN_AFTER: Duration = Duration::from_secs(2);
/// Caches, which cost time to rebuild, are dropped after this much more.
const TRIM_AFTER: Duration = Duration::from_secs(28);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pause {
    /// Return the memory that is free already.
    Return,
    /// Drop what can be rebuilt, then return the memory.
    Trim,
}

/// Lines of standard input, read on their own thread.
pub struct Input {
    rx: Receiver<std::io::Result<String>>,
    waits: [Duration; 2],
}

impl Input {
    pub fn stdin() -> Input {
        let (tx, rx) = channel();
        std::thread::Builder::new()
            .name("rh-input".into())
            .spawn(move || {
                for line in std::io::stdin().lines() {
                    let failed = line.is_err();
                    if tx.send(line).is_err() || failed {
                        return;
                    }
                }
            })
            .expect("the input thread starts");
        Input { rx, waits: [RETURN_AFTER, TRIM_AFTER] }
    }

    /// The next line (None at the end of the input). `pause` runs at most
    /// once per kind while waiting for it.
    pub fn next(&self, mut pause: impl FnMut(Pause)) -> Option<std::io::Result<String>> {
        for (wait, kind) in self.waits.into_iter().zip([Pause::Return, Pause::Trim]) {
            match self.rx.recv_timeout(wait) {
                Ok(line) => return Some(line),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => pause(kind),
            }
        }
        self.rx.recv().ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_run_once_each_and_only_while_waiting() {
        let (tx, rx) = channel();
        let input = Input { rx, waits: [Duration::from_millis(20), Duration::from_millis(20)] };
        let mut seen = Vec::new();
        tx.send(Ok("a".to_string())).unwrap();
        assert_eq!(input.next(|p| seen.push(p)).unwrap().unwrap(), "a");
        assert!(seen.is_empty(), "a waiting command is taken at once");
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            tx.send(Ok("b".to_string())).unwrap();
        });
        assert_eq!(input.next(|p| seen.push(p)).unwrap().unwrap(), "b");
        assert_eq!(seen, [Pause::Return, Pause::Trim]);
        sender.join().unwrap();
        assert!(input.next(|p| seen.push(p)).is_none(), "end of input");
        assert_eq!(seen.len(), 2);
    }
}
