//! This computer's side of the display protocol, as the app's desktop windows play it: every
//! message from Linux decoded and validated, toplevels configured as focused, frames painted
//! into a buffer per window and acknowledged, so the next one comes.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use bytes::Bytes;
use cm_desktop_wire::{Decoder, FrameRect, Role, ToGuest, ToHost, WindowId, unpack_rect};

const PIXEL: usize = 4;

pub struct Window {
    pub role: Role,
    pub width: u32,
    pub height: u32,
    pixels: Option<Buffer>,
}

struct Buffer {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

#[derive(Default)]
pub struct Screen {
    decoder: Decoder,
    pub hello: Option<(u32, Option<String>)>,
    pub windows: BTreeMap<WindowId, Window>,
    pub titles: BTreeMap<WindowId, String>,
    /// Every message, by type, in order of first appearance.
    pub kinds: Vec<(String, u64)>,
    pub frames: u64,
    pub frame_bytes: u64,
    pub first_window: Option<Instant>,
    pub first_frame: Option<Instant>,
    pub exited: Option<Option<i32>>,
}

impl Screen {
    pub fn hello() -> Bytes {
        message_bytes(&ToGuest::Hello {
            version: cm_desktop_wire::VERSION,
            scale: 2,
            output_width: 1440,
            output_height: 900,
            dark: false,
            frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
            scale_120: None,
            work_area: None,
            sound: false,
        })
    }

    /// Takes Linux's bytes and returns this computer's answers; an error ends the session, as
    /// in the app.
    pub fn receive(&mut self, bytes: &[u8]) -> Result<Vec<Bytes>, String> {
        self.decoder.push(bytes);
        let mut answers = Vec::new();
        while let Some((message, payload)) = self
            .decoder
            .next::<ToHost>()
            .map_err(|error| format!("undecodable: {error}"))?
        {
            message
                .validate(payload.len())
                .map_err(|error| format!("invalid {message:?}: {error}"))?;
            self.count(&message);
            match message {
                ToHost::Hello {
                    version,
                    app_version,
                    ..
                } => self.hello = Some((version, app_version)),
                ToHost::Window {
                    id,
                    role,
                    width,
                    height,
                    ..
                } => {
                    let is_new = !self.windows.contains_key(&id);
                    let window = self.windows.entry(id).or_insert(Window {
                        role,
                        width,
                        height,
                        pixels: None,
                    });
                    window.width = width;
                    window.height = height;
                    if is_new && role == Role::Toplevel {
                        self.first_window.get_or_insert_with(Instant::now);
                        answers.push(message_bytes(&ToGuest::Configure {
                            id,
                            width,
                            height,
                            activated: true,
                            maximized: false,
                            fullscreen: false,
                        }));
                    }
                }
                ToHost::Title { id, title } => {
                    self.titles.insert(id, title);
                }
                ToHost::Closed { id } => {
                    self.windows.remove(&id);
                }
                ToHost::Frame {
                    id,
                    serial,
                    width,
                    height,
                    rects,
                    ..
                } => {
                    self.paint(id, width, height, &rects, &payload)?;
                    self.frames += 1;
                    self.frame_bytes += payload.len() as u64;
                    if self
                        .windows
                        .get(&id)
                        .is_some_and(|window| window.role == Role::Toplevel)
                    {
                        self.first_frame.get_or_insert_with(Instant::now);
                    }
                    answers.push(message_bytes(&ToGuest::FrameDone { id, serial }));
                }
                ToHost::Exited { code } => self.exited = Some(code),
                _ => {}
            }
        }
        Ok(answers)
    }

    fn count(&mut self, message: &ToHost) {
        let kind = serde_json::to_value(message)
            .ok()
            .and_then(|value| value.get("type")?.as_str().map(str::to_owned))
            .unwrap_or_else(|| "?".to_owned());
        match self.kinds.iter_mut().find(|(seen, _)| *seen == kind) {
            Some((_, count)) => *count += 1,
            None => self.kinds.push((kind, 1)),
        }
    }

    fn paint(
        &mut self,
        id: WindowId,
        width: u32,
        height: u32,
        rects: &[FrameRect],
        payload: &[u8],
    ) -> Result<(), String> {
        let Some(window) = self.windows.get_mut(&id) else {
            return Err(format!("a frame for unknown window {id}"));
        };
        let buffer = window
            .pixels
            .get_or_insert_with(|| Buffer::new(width, height));
        if buffer.width != width || buffer.height != height {
            *buffer = Buffer::new(width, height);
        }
        let mut offset = 0_usize;
        for rect in rects {
            let end = offset + rect.len as usize;
            let block = payload
                .get(offset..end)
                .ok_or_else(|| "a frame shorter than its rectangles".to_owned())?;
            offset = end;
            let pixels = unpack_rect(block, rect.width, rect.height)
                .map_err(|error| format!("frame pixels: {error}"))?;
            if rect.x + rect.width > width || rect.y + rect.height > height {
                return Err("a rectangle outside its frame".to_owned());
            }
            let row = rect.width as usize * PIXEL;
            for line in 0..rect.height as usize {
                let from = line * row;
                let to = ((rect.y as usize + line) * width as usize + rect.x as usize) * PIXEL;
                buffer.bgra[to..to + row].copy_from_slice(&pixels[from..from + row]);
            }
        }
        Ok(())
    }

    /// Each toplevel's last picture as a PNG named after `label`.
    pub fn save(&self, folder: &Path, label: &str) -> Vec<PathBuf> {
        let mut saved = Vec::new();
        for (id, window) in &self.windows {
            let (Role::Toplevel, Some(buffer)) = (window.role, &window.pixels) else {
                continue;
            };
            let mut rgba = buffer.bgra.clone();
            for pixel in rgba.as_chunks_mut::<PIXEL>().0 {
                pixel.swap(0, 2);
            }
            let Some(image) = image::RgbaImage::from_raw(buffer.width, buffer.height, rgba) else {
                continue;
            };
            let path = folder.join(format!("{label}-window-{id}.png"));
            if image.save(&path).is_ok() {
                saved.push(path);
            }
        }
        saved
    }

    /// The toplevels: id, size and title.
    pub fn describe(&self) -> String {
        self.windows
            .iter()
            .filter(|(_, window)| window.role == Role::Toplevel)
            .map(|(id, window)| {
                format!(
                    "{id}: {}x{} {:?}",
                    window.width,
                    window.height,
                    self.titles.get(id).map_or("", String::as_str)
                )
            })
            .collect::<Vec<_>>()
            .join("; ")
    }
}

impl Buffer {
    fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            bgra: vec![0; width as usize * height as usize * PIXEL],
        }
    }
}

fn message_bytes(message: &ToGuest) -> Bytes {
    Bytes::from(cm_desktop_wire::encode(message, b"").unwrap())
}
