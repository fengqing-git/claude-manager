//! This computer's side of a desktop session: decodes and checks what Linux sends, keeps each
//! window's pixels, and acknowledges frames as the app's windows would.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use cm_desktop_wire::{Decoder, FrameRect, Role, ToGuest, ToHost, WindowId, encode, unpack_rect};
use cm_instance::{
    ExitStatus, InstanceRuntime, SessionCommand, SessionEvent, SessionHandle, SessionRequest,
};

pub const SESSION: &str = "/usr/local/libexec/cm/cm-desktop-session";

pub struct HostWindow {
    pub role: Role,
    pub parent: Option<WindowId>,
    /// Logical pixels; a popup's position is relative to its toplevel.
    pub rect: (i32, i32, u32, u32),
    pub title: Option<String>,
    pub scale: u32,
    /// The exact scale, when the hello gave one.
    pub scale_120: Option<u32>,
    pub width: u32,
    pub height: u32,
    /// BGRA, premultiplied.
    pub pixels: Vec<u8>,
    pub frames: u64,
    /// Whether the last frame covered the whole buffer.
    pub was_last_whole: bool,
    /// Each frame's width and height, until a test clears it.
    pub frame_sizes: BTreeSet<(u32, u32)>,
}

impl HostWindow {
    /// Alpha of the four corner pixels.
    pub fn corner_alphas(&self) -> [u8; 4] {
        let (width, height) = (self.width as usize, self.height as usize);
        if width == 0 || height == 0 || self.pixels.len() < width * height * 4 {
            return [0; 4];
        }
        let alpha = |x: usize, y: usize| self.pixels[(y * width + x) * 4 + 3];
        [
            alpha(0, 0),
            alpha(width - 1, 0),
            alpha(0, height - 1),
            alpha(width - 1, height - 1),
        ]
    }
}

/// One frame as this side saw it, for `desktop-perf`.
#[derive(Debug, Clone)]
pub struct FrameRecord {
    pub id: WindowId,
    pub serial: u64,
    pub arrived: Instant,
    pub acked: Instant,
    pub decode: Duration,
    pub wire: usize,
    pub area: u64,
    pub full: u64,
    pub rects: usize,
}

/// A frame kept whole for replaying elsewhere: its size, rectangles and payload.
pub struct Captured {
    pub width: u32,
    pub height: u32,
    pub rects: Vec<FrameRect>,
    pub payload: Vec<u8>,
}

pub struct Host {
    session: SessionHandle,
    decoder: Decoder,
    pub windows: BTreeMap<WindowId, HostWindow>,
    /// Every message but frames, in order.
    pub messages: Vec<ToHost>,
    /// Claude Desktop's icon (PNG), as Linux sent it after hello.
    pub app_icon: Option<Vec<u8>>,
    pub stderr: Vec<u8>,
    pub frames: u64,
    pub payload_bytes: u64,
    pub wire_bytes: u64,
    pub first_frame: Option<Instant>,
    pub last_frame: Option<Instant>,
    pub exit: Option<ExitStatus>,
    pub error: Option<String>,
    /// Answer a frame as soon as it arrives, before decoding it (`desktop-perf`).
    pub ack_first: bool,
    /// With `ack_first`: as if a page took this long to draw each frame, one after another,
    /// answering each when done (`E2E_PERF_PAGE_MS`).
    pub page_time: Duration,
    /// With `ack_first`: each answer this much later still, frames overlapping, as a long way
    /// back would (`E2E_PERF_ACK_DELAY_MS`).
    pub ack_delay: Duration,
    /// Frames the stand-in page has not answered yet, oldest first: when, and their record.
    page_queue: VecDeque<(Instant, WindowId, u64, usize)>,
    page_free_at: Option<Instant>,
    /// Keep sizes but not pixels: this side's decoding stays out of the timings.
    pub skip_pixels: bool,
    pub frame_log: Vec<FrameRecord>,
    /// Frames still to keep whole in `captured`.
    pub capture_left: usize,
    pub captured: Vec<Captured>,
}

impl Host {
    /// `extra` are more arguments for the display program (the launcher passes them on).
    pub async fn open(
        runtime: &InstanceRuntime,
        buttons: &str,
        secret: &str,
        extra: &[&str],
    ) -> anyhow::Result<Self> {
        Self::open_with(runtime, buttons, secret, extra, Vec::new()).await
    }

    /// `open` with more environment for the display program.
    pub async fn open_with(
        runtime: &InstanceRuntime,
        buttons: &str,
        secret: &str,
        extra: &[&str],
        more_env: Vec<(String, String)>,
    ) -> anyhow::Result<Self> {
        let mut env = vec![("DESKTOP_DISPLAY_TRACE".to_owned(), "1".to_owned())];
        env.extend(more_env);
        let mut command = vec![
            SESSION.to_owned(),
            "--buttons".to_owned(),
            buttons.to_owned(),
        ];
        command.extend(extra.iter().map(|word| (*word).to_owned()));
        let session = runtime
            .open_session(SessionRequest {
                cwd: "/".into(),
                command: SessionCommand::Exec(command),
                pty: None,
                // Kinds and sizes of what the app reads from pastes and drops, never content.
                env,
                is_task: false,
            })
            .await?;
        Self::started(session, secret).await
    }

    /// Opened the way the daemon opens it, so a stop knows it is Claude Desktop's.
    pub async fn open_as_daemon(runtime: &InstanceRuntime, secret: &str) -> anyhow::Result<Self> {
        let session = runtime
            .open_desktop_session(cm_instance::DesktopButtons::Hidden)
            .await?;
        Self::started(session, secret).await
    }

    async fn started(session: SessionHandle, secret: &str) -> anyhow::Result<Self> {
        session
            .input()
            .write(format!("{secret}\n").into_bytes())
            .await?;
        Ok(Self {
            session,
            decoder: Decoder::new(),
            windows: BTreeMap::new(),
            messages: Vec::new(),
            app_icon: None,
            stderr: Vec::new(),
            frames: 0,
            payload_bytes: 0,
            wire_bytes: 0,
            first_frame: None,
            last_frame: None,
            exit: None,
            error: None,
            ack_first: false,
            page_time: Duration::ZERO,
            ack_delay: Duration::ZERO,
            page_queue: VecDeque::new(),
            page_free_at: None,
            skip_pixels: false,
            frame_log: Vec::new(),
            capture_left: 0,
            captured: Vec::new(),
        })
    }

    pub async fn send(&self, message: &ToGuest) -> anyhow::Result<()> {
        message.validate()?;
        self.session.input().write(encode(message, &[])?).await?;
        Ok(())
    }

    /// A message with its payload (clipboard data, a file chunk).
    pub async fn send_with_payload(&self, message: &ToGuest, payload: &[u8]) -> anyhow::Result<()> {
        message.validate()?;
        message.validate_payload(payload.len())?;
        self.session
            .input()
            .write(encode(message, payload)?)
            .await?;
        Ok(())
    }

    /// What the display program traced since `since` bytes of its stderr.
    pub fn traces_since(&self, since: usize) -> Vec<String> {
        String::from_utf8_lossy(&self.stderr[since.min(self.stderr.len())..])
            .lines()
            .filter_map(|line| line.strip_prefix("cm-desktop-display: "))
            .map(str::to_owned)
            .collect()
    }

    pub async fn eof(&self) -> anyhow::Result<()> {
        self.session.input().eof().await?;
        Ok(())
    }

    /// Handles events until `done` holds, the session ends, or `limit` passes.
    pub async fn pump_until(
        &mut self,
        limit: Duration,
        mut done: impl FnMut(&Host) -> bool,
    ) -> bool {
        let finished = tokio::time::timeout(limit, async {
            loop {
                if done(self) {
                    return true;
                }
                if !self.next().await {
                    return done(self);
                }
            }
        })
        .await;
        finished.unwrap_or(false)
    }

    pub async fn pump_for(&mut self, duration: Duration) {
        self.pump_until(duration, |_| false).await;
    }

    /// Waits until no frame has come for `quiet`, at most `limit`.
    pub async fn settle(&mut self, quiet: Duration, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            let since = self.last_frame.map_or(Duration::MAX, |last| last.elapsed());
            if since >= quiet {
                return true;
            }
            let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let wait = (quiet - since).min(left);
            self.pump_for(wait).await;
            if self.exit.is_some() {
                return false;
            }
        }
    }

    /// Claude Desktop's main window (a keyring prompt may come first).
    pub fn toplevel(&self) -> Option<WindowId> {
        self.windows
            .iter()
            .find(|(_, window)| {
                window.role == Role::Toplevel
                    && window.frames > 0
                    && window.title.as_deref() == Some("Claude")
            })
            .map(|(id, _)| *id)
    }

    pub fn messages_since(&self, start: usize) -> &[ToHost] {
        &self.messages[start.min(self.messages.len())..]
    }

    async fn next(&mut self) -> bool {
        if self.exit.is_some() || self.error.is_some() {
            return false;
        }
        let event = match self.page_queue.front().map(|(due, ..)| *due) {
            Some(due) => {
                tokio::select! {
                    () = tokio::time::sleep_until(due.into()) => {
                        if let Err(error) = self.answer_drawn().await {
                            self.error = Some(format!("{error:#}"));
                            return false;
                        }
                        return true;
                    }
                    event = self.session.recv() => event,
                }
            }
            None => self.session.recv().await,
        };
        match event {
            Some(SessionEvent::Stdout(bytes)) => {
                self.wire_bytes += bytes.len() as u64;
                self.decoder.push(&bytes);
                if let Err(error) = self.drain().await {
                    self.error = Some(format!("{error:#}"));
                    return false;
                }
                true
            }
            Some(SessionEvent::Stderr(bytes)) => {
                self.stderr.extend_from_slice(&bytes);
                true
            }
            Some(SessionEvent::Exit(status)) => {
                self.exit = Some(status);
                false
            }
            Some(_) => true,
            None => {
                self.exit = Some(ExitStatus::Lost);
                false
            }
        }
    }

    /// The stand-in page's frames whose drawing time is up.
    async fn answer_drawn(&mut self) -> anyhow::Result<()> {
        let now = Instant::now();
        while let Some(&(due, id, serial, record)) = self.page_queue.front() {
            if due > now {
                break;
            }
            self.page_queue.pop_front();
            self.send(&ToGuest::FrameDone { id, serial }).await?;
            if let Some(record) = self.frame_log.get_mut(record) {
                record.acked = Instant::now();
            }
        }
        Ok(())
    }

    async fn drain(&mut self) -> anyhow::Result<()> {
        while let Some((message, payload)) = self.decoder.next::<ToHost>()? {
            message
                .validate(payload.len())
                .with_context(|| format!("invalid message from Linux: {}", kind(&message)))?;
            match message {
                ToHost::Frame {
                    id,
                    serial,
                    scale,
                    scale_120,
                    width,
                    height,
                    rects,
                } => {
                    let arrived = Instant::now();
                    let mut acked = arrived;
                    if self.ack_first && !(self.page_time.is_zero() && self.ack_delay.is_zero()) {
                        let start = self.page_free_at.map_or(arrived, |free| free.max(arrived));
                        let drawn = start + self.page_time;
                        self.page_free_at = Some(drawn);
                        self.page_queue.push_back((
                            drawn + self.ack_delay,
                            id,
                            serial,
                            self.frame_log.len(),
                        ));
                    } else if self.ack_first {
                        self.send(&ToGuest::FrameDone { id, serial }).await?;
                        acked = Instant::now();
                    }
                    let decoding = Instant::now();
                    self.apply_frame(id, (scale, scale_120), width, height, &rects, &payload)?;
                    let decode = decoding.elapsed();
                    if !self.ack_first {
                        self.send(&ToGuest::FrameDone { id, serial }).await?;
                        acked = Instant::now();
                    }
                    let area = rects
                        .iter()
                        .map(|rect| u64::from(rect.width) * u64::from(rect.height))
                        .sum();
                    self.frame_log.push(FrameRecord {
                        id,
                        serial,
                        arrived,
                        acked,
                        decode,
                        wire: payload.len(),
                        area,
                        full: u64::from(width) * u64::from(height),
                        rects: rects.len(),
                    });
                    if self.capture_left > 0 {
                        self.capture_left -= 1;
                        self.captured.push(Captured {
                            width,
                            height,
                            rects: rects.clone(),
                            payload: payload.clone(),
                        });
                    }
                }
                ToHost::AppIcon { .. } => {
                    self.app_icon = Some(payload.clone());
                    self.record(message);
                }
                other => self.record(other),
            }
        }
        Ok(())
    }

    fn apply_frame(
        &mut self,
        id: WindowId,
        (scale, scale_120): (u32, Option<u32>),
        width: u32,
        height: u32,
        rects: &[cm_desktop_wire::FrameRect],
        payload: &[u8],
    ) -> anyhow::Result<()> {
        let Some(window) = self.windows.get_mut(&id) else {
            bail!("a frame for window {id}, which Linux never announced");
        };
        if (window.width, window.height, window.scale, window.scale_120)
            != (width, height, scale, scale_120)
        {
            window.width = width;
            window.height = height;
            window.scale = scale;
            window.scale_120 = scale_120;
            window.pixels = vec![0; width as usize * height as usize * 4];
            let covers = rects.iter().any(|rect| {
                rect.x == 0 && rect.y == 0 && rect.width == width && rect.height == height
            });
            if !covers {
                bail!("the first frame at a new size is not whole");
            }
        }
        window.was_last_whole = rects
            .iter()
            .any(|rect| rect.x == 0 && rect.y == 0 && rect.width == width && rect.height == height);
        let mut offset = 0usize;
        for rect in rects.iter().filter(|_| !self.skip_pixels) {
            let block = &payload[offset..offset + rect.len as usize];
            offset += rect.len as usize;
            let pixels = unpack_rect(block, rect.width, rect.height)?;
            let row = rect.width as usize * 4;
            for line in 0..rect.height as usize {
                let to = ((rect.y as usize + line) * width as usize + rect.x as usize) * 4;
                window.pixels[to..to + row].copy_from_slice(&pixels[line * row..(line + 1) * row]);
            }
        }
        window.frame_sizes.insert((width, height));
        window.frames += 1;
        self.frames += 1;
        self.payload_bytes += payload.len() as u64;
        let now = Instant::now();
        self.first_frame.get_or_insert(now);
        self.last_frame = Some(now);
        Ok(())
    }

    fn record(&mut self, message: ToHost) {
        match &message {
            ToHost::Window {
                id,
                role,
                parent,
                x,
                y,
                width,
                height,
            } => {
                let window = self.windows.entry(*id).or_insert_with(|| HostWindow {
                    role: *role,
                    parent: *parent,
                    rect: (0, 0, 0, 0),
                    title: None,
                    scale: 0,
                    scale_120: None,
                    width: 0,
                    height: 0,
                    pixels: Vec::new(),
                    frames: 0,
                    was_last_whole: false,
                    frame_sizes: BTreeSet::new(),
                });
                window.rect = (*x, *y, *width, *height);
                window.parent = *parent;
            }
            ToHost::Title { id, title } => {
                if let Some(window) = self.windows.get_mut(id) {
                    window.title = Some(title.clone());
                }
            }
            ToHost::Closed { id } => {
                self.windows.remove(id);
            }
            _ => {}
        }
        self.messages.push(message);
    }

    /// Pixels of a window that differ between two copies, within a logical rectangle.
    pub fn changed_pixels(before: &[u8], after: &[u8]) -> usize {
        before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count()
    }

    pub fn save_png(&self, id: WindowId, path: &Path) -> anyhow::Result<()> {
        let window = self.windows.get(&id).context("no such window")?;
        save_png(&window.pixels, window.width, window.height, path)
    }
}

/// BGRA premultiplied to an RGBA PNG.
pub fn save_png(pixels: &[u8], width: u32, height: u32, path: &Path) -> anyhow::Result<()> {
    let mut rgba = Vec::with_capacity(pixels.len());
    for pixel in pixels.as_chunks::<4>().0 {
        let alpha = u32::from(pixel[3]);
        let straight = |channel: u8| {
            (u32::from(channel) * 255 + alpha / 2)
                .checked_div(alpha)
                .map_or(0, |value| value.min(255) as u8)
        };
        rgba.extend_from_slice(&[
            straight(pixel[2]),
            straight(pixel[1]),
            straight(pixel[0]),
            pixel[3],
        ]);
    }
    let image = image::RgbaImage::from_raw(width, height, rgba).context("pixel count")?;
    image.save(path)?;
    Ok(())
}

pub fn kind(message: &ToHost) -> &'static str {
    match message {
        ToHost::Hello { .. } => "hello",
        ToHost::Window { .. } => "window",
        ToHost::Title { .. } => "title",
        ToHost::Limits { .. } => "limits",
        ToHost::Request { .. } => "request",
        ToHost::Closed { .. } => "closed",
        ToHost::Frame { .. } => "frame",
        ToHost::Cursor { .. } => "cursor",
        ToHost::Sound { .. } => "sound",
        ToHost::TextInput { .. } => "text_input",
        ToHost::Clipboard { .. } => "clipboard",
        ToHost::ClipboardImage { .. } => "clipboard_image",
        ToHost::AppIcon { .. } => "app_icon",
        ToHost::OpenUrl { .. } => "open_url",
        ToHost::OpenPath { .. } => "open_path",
        ToHost::ChooseFolders { .. } => "choose_folders",
        ToHost::ChooseClosed { .. } => "choose_closed",
        ToHost::Folders { .. } => "folders",
        ToHost::Exited { .. } => "exited",
    }
}
