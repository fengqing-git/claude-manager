//! This computer's clipboard, for what programs in Linux copy (`terminal.attach` with
//! `clipboard`). Written only, never read; failures stay silent so nothing lands in the
//! terminal.

#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg_attr(windows, path = "windows.rs")]
#[cfg_attr(not(any(target_os = "macos", windows)), path = "unsupported.rs")]
mod platform;

use std::io;
use std::sync::Arc;
use std::sync::mpsc::{self, Sender};

type WriteFn = Arc<dyn Fn(&str) -> io::Result<()> + Send + Sync>;

/// Whether copies can reach the clipboard here.
pub(crate) fn is_available() -> bool {
    platform::is_available()
}

/// Writes copies one at a time, in order, on a thread of its own, so the session never waits.
pub(crate) struct ClipboardWriter {
    write: WriteFn,
    queue: Option<Sender<String>>,
}

impl ClipboardWriter {
    pub(crate) fn new() -> Self {
        Self::using(Arc::new(platform::write))
    }

    fn using(write: WriteFn) -> Self {
        Self { write, queue: None }
    }

    pub(crate) fn write(&mut self, text: String) {
        if self.queue.is_none() {
            let (queue, copies) = mpsc::channel::<String>();
            let write = Arc::clone(&self.write);
            let spawned = std::thread::Builder::new()
                .name("cm-clipboard".to_owned())
                .spawn(move || {
                    for text in copies {
                        let _ = write(&text);
                    }
                });
            if spawned.is_err() {
                return;
            }
            self.queue = Some(queue);
        }
        if let Some(queue) = &self.queue {
            let _ = queue.send(text);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::*;

    #[test]
    fn writes_copies_in_order_without_waiting() {
        let (done, finished) = mpsc::channel();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let recorder = Arc::clone(&seen);
        let mut writer = ClipboardWriter::using(Arc::new(move |text: &str| {
            std::thread::sleep(Duration::from_millis(5));
            recorder.lock().unwrap().push(text.to_owned());
            if text == "c" {
                let _ = done.send(());
            }
            Err(io::Error::other("ignored"))
        }));
        for text in ["a", "b", "c"] {
            writer.write(text.to_owned());
        }
        finished.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(*seen.lock().unwrap(), ["a", "b", "c"]);
    }
}
