//! What the app copies goes to this computer: text as `clipboard`, a PNG image as
//! `clipboard_image`, read without blocking and dropped when a newer copy comes.

use std::os::fd::AsFd;
use std::time::Duration;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{Interest, Mode, PostAction};
use cm_desktop_wire::{MAX_CLIPBOARD_BYTES, MAX_CLIPBOARD_IMAGE_BYTES, ToHost};
use wayland_server::Resource;
use wayland_server::protocol::wl_data_source::WlDataSource;

use crate::linux::clipboard::SourceData;
use crate::linux::state::State;

/// Text types, preferred first.
const TEXT_TYPES: [&str; 5] = [
    "text/plain;charset=utf-8",
    "UTF8_STRING",
    "text/plain",
    "TEXT",
    "STRING",
];
const IMAGE: &str = "image/png";
/// How long a copying app gets to hand over its data.
const READ_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
enum Kind {
    Text,
    Image,
}

impl State {
    /// Reads what the app copied, text and a PNG image, and passes it to this computer.
    pub fn read_for_host(&mut self, source: &WlDataSource) {
        let types = source
            .data::<SourceData>()
            .map(SourceData::types)
            .unwrap_or_default();
        let offers = |kind: &str| types.iter().any(|offered| offered == kind);
        if let Some(text) = TEXT_TYPES.iter().find(|kind| offers(kind)) {
            self.read_kind(source, text, Kind::Text);
        }
        if offers(IMAGE) {
            self.read_kind(source, IMAGE, Kind::Image);
        }
    }

    fn read_kind(&mut self, source: &WlDataSource, mime: &str, kind: Kind) {
        let limit = match kind {
            Kind::Text => MAX_CLIPBOARD_BYTES,
            Kind::Image => MAX_CLIPBOARD_IMAGE_BYTES,
        };
        let Ok((reader, writer)) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC) else {
            return;
        };
        if rustix::fs::fcntl_setfl(&reader, rustix::fs::OFlags::NONBLOCK).is_err() {
            return;
        }
        source.send(mime.to_owned(), writer.as_fd());
        drop(writer);
        let generation = self.clipboard.generation;
        let mut data = Vec::new();
        let read = self.loop_handle.insert_source(
            Generic::new(reader, Interest::READ, Mode::Level),
            move |_, reader, state: &mut State| {
                let mut chunk = vec![0u8; 64 << 10];
                loop {
                    match rustix::io::read(&**reader, &mut chunk) {
                        Ok(0) => {
                            state.copied(generation, kind, std::mem::take(&mut data));
                            return Ok(PostAction::Remove);
                        }
                        Ok(count) => {
                            data.extend_from_slice(&chunk[..count]);
                            if data.len() > limit {
                                eprintln!(
                                    "cm-desktop-display: copied data over the limit; not passed on"
                                );
                                return Ok(PostAction::Remove);
                            }
                        }
                        Err(rustix::io::Errno::AGAIN) => return Ok(PostAction::Continue),
                        Err(rustix::io::Errno::INTR) => {}
                        Err(_) => return Ok(PostAction::Remove),
                    }
                }
            },
        );
        if let Ok(token) = read {
            let handle = self.loop_handle.clone();
            let _ = self.loop_handle.insert_source(
                Timer::from_duration(READ_TIMEOUT),
                move |_, _, _| {
                    handle.remove(token);
                    TimeoutAction::Drop
                },
            );
        }
    }

    fn copied(&mut self, generation: u64, kind: Kind, data: Vec<u8>) {
        if generation != self.clipboard.generation || data.is_empty() {
            return;
        }
        match kind {
            Kind::Text => match String::from_utf8(data) {
                Ok(text) => self.send(&ToHost::Clipboard { text }),
                Err(_) => eprintln!("cm-desktop-display: copied text is not UTF-8; not passed on"),
            },
            Kind::Image => self.host.send_with_payload(
                &ToHost::ClipboardImage {
                    mime: IMAGE.to_owned(),
                },
                &data,
            ),
        }
    }
}
