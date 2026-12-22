//! The link to this computer: `ToGuest` messages on stdin, `ToHost` messages on stdout, each
//! on its own thread so the compositor never blocks on the channel.

use std::io::{Read, Write};
use std::sync::{Arc, mpsc};

use cm_desktop_wire::{Decoder, ToGuest, ToHost, encode};

use crate::latest::Latest;
use crate::linux::frame_out::{FrameJob, FrameWriter, Unsent};
use crate::on_panic::OnPanic;

/// Sound kept for a writer that is behind: 200 ms. Older sound is dropped, never late.
const MAX_SOUND_WAITING: usize = 10;

pub(crate) enum FromHost {
    /// A checked message and its payload (clipboard data, a file chunk, or empty).
    Message(ToGuest, Vec<u8>),
    /// Stdin ended or stdout broke: this computer is gone.
    Gone,
    /// The stream is out of step or a message broke the rules; the session must end.
    Broken(String),
    /// The writer could not encode a frame.
    Unsent(Unsent),
}

enum Outgoing {
    Bytes(Vec<u8>),
    Frame(FrameJob),
    Flushed(mpsc::Sender<()>),
    /// Sound waits, which goes before whatever else does.
    Sound,
}

#[derive(Clone)]
pub(crate) struct HostLink {
    outgoing: mpsc::Sender<Outgoing>,
    sound: Arc<Latest<Vec<u8>>>,
}

impl HostLink {
    pub fn send(&self, message: &ToHost) {
        if let Err(error) = message.validate(0) {
            eprintln!("cm-desktop-display: not sending an invalid message: {error}");
            return;
        }
        match encode(message, &[]) {
            Ok(bytes) => {
                let _ = self.outgoing.send(Outgoing::Bytes(bytes));
            }
            Err(error) => eprintln!("cm-desktop-display: could not encode a message: {error}"),
        }
    }

    /// A message whose payload is not a frame (a copied image).
    pub fn send_with_payload(&self, message: &ToHost, payload: &[u8]) {
        if let Err(error) = message.validate(payload.len()) {
            eprintln!("cm-desktop-display: not sending an invalid message: {error}");
            return;
        }
        match encode(message, payload) {
            Ok(bytes) => {
                let _ = self.outgoing.send(Outgoing::Bytes(bytes));
            }
            Err(error) => eprintln!("cm-desktop-display: could not encode a message: {error}"),
        }
    }

    /// Sound does not wait behind frames, nor frames behind more than a little of it.
    pub fn send_sound(&self, message: &ToHost, samples: &[u8]) {
        let is_valid = message.validate(samples.len()).is_ok();
        if let Some(bytes) = encode(message, samples).ok().filter(|_| is_valid)
            && self.sound.push(bytes)
        {
            let _ = self.outgoing.send(Outgoing::Sound);
        }
    }

    /// The writer thread compresses the frame, then writes it after what was sent before.
    pub fn send_frame(&self, frame: FrameJob) {
        let _ = self.outgoing.send(Outgoing::Frame(frame));
    }

    /// Waits until everything sent so far is written, or `timeout` passes.
    pub fn flush(&self, timeout: std::time::Duration) -> bool {
        let (done, flushed) = mpsc::channel();
        if self.outgoing.send(Outgoing::Flushed(done)).is_err() {
            return false;
        }
        flushed.recv_timeout(timeout).is_ok()
    }
}

/// Starts both threads. Stdin's messages and the end of either stream arrive on `events`.
pub(crate) fn start(events: calloop::channel::Sender<FromHost>) -> std::io::Result<HostLink> {
    let (outgoing, queue) = mpsc::channel();
    let sound = Arc::new(Latest::new(MAX_SOUND_WAITING));
    let waiting = Arc::clone(&sound);
    let reader_events = events.clone();
    std::thread::Builder::new()
        .name("host-reader".into())
        .spawn(move || read_stdin(&reader_events))?;
    std::thread::Builder::new()
        .name("host-writer".into())
        .spawn(move || write_stdout(&queue, &waiting, &events))?;
    Ok(HostLink { outgoing, sound })
}

fn read_stdin(events: &calloop::channel::Sender<FromHost>) {
    let _ending = end_on_panic(events, "the host reader failed");
    let mut stdin = std::io::stdin().lock();
    let mut decoder = Decoder::new();
    let mut buffer = vec![0; 64 << 10];
    loop {
        let read = match stdin.read(&mut buffer) {
            Ok(0) => {
                let _ = events.send(FromHost::Gone);
                return;
            }
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                let _ = events.send(FromHost::Gone);
                return;
            }
        };
        decoder.push(&buffer[..read]);
        loop {
            match decoder.next::<ToGuest>() {
                Ok(None) => break,
                Ok(Some((message, payload))) => {
                    let verdict = message
                        .validate_payload(payload.len())
                        .and_then(|()| message.validate())
                        .map_err(|error| error.to_string());
                    let event = match verdict {
                        Ok(()) => FromHost::Message(message, payload),
                        Err(reason) => FromHost::Broken(reason),
                    };
                    let is_broken = matches!(event, FromHost::Broken(_));
                    if events.send(event).is_err() || is_broken {
                        return;
                    }
                }
                Err(error) => {
                    let _ = events.send(FromHost::Broken(error.to_string()));
                    return;
                }
            }
        }
    }
}

fn write_stdout(
    queue: &mpsc::Receiver<Outgoing>,
    sound: &Latest<Vec<u8>>,
    events: &calloop::channel::Sender<FromHost>,
) {
    let _ending = end_on_panic(events, "the frame writer failed");
    let mut stdout = std::io::stdout().lock();
    let mut frames = FrameWriter::new();
    for outgoing in queue {
        let written = write_sound(sound, &mut stdout).and_then(|()| match outgoing {
            Outgoing::Sound => Ok(()),
            Outgoing::Bytes(bytes) => stdout.write_all(&bytes).and_then(|()| stdout.flush()),
            Outgoing::Flushed(done) => {
                let _ = done.send(());
                Ok(())
            }
            Outgoing::Frame(frame) => frames.write(frame, &mut stdout, events),
        });
        if written.is_err() {
            let _ = events.send(FromHost::Gone);
            return;
        }
    }
}

fn write_sound(sound: &Latest<Vec<u8>>, stdout: &mut impl Write) -> std::io::Result<()> {
    let waiting = sound.take();
    if waiting.is_empty() {
        return Ok(());
    }
    for bytes in &waiting {
        stdout.write_all(bytes)?;
    }
    stdout.flush()
}

/// Each stream thread holds a sender, so the channel never closes while the other lives: a
/// thread that panics ends the session itself, or it would wait for frames that never come.
fn end_on_panic<'a>(
    events: &'a calloop::channel::Sender<FromHost>,
    reason: &'static str,
) -> OnPanic<impl FnMut() + 'a> {
    OnPanic(move || {
        let _ = events.send(FromHost::Broken(reason.to_owned()));
    })
}
