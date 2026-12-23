//! One desktop session (an account's Claude Desktop or Google Chrome) as a task: it reads
//! Linux's messages, keeps the native windows and their pages, and carries out what the engine
//! decides. It ends with the app, which Linux ends once its last window is closed; on `quit`
//! (from a window or from Claude Manager), and once the person closed every window here though
//! Linux kept them; or when this program quits. What the person asks the app for as it ends,
//! the next session does (`ending`).

mod bar;
mod copies;
mod effects;
mod ending;
mod icon;
mod operator;
mod picker;
mod sound;
mod transfers;
mod windows;

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::AtomicU32;
use std::time::Duration;

use cm_desktop_wire::WindowId;
use cm_model::{DesktopApp, InstanceId};
use cm_proto::{ApiError, ErrorCode};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, Theme, WebviewWindow};
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;

pub(super) use self::picker::{ListingReply, PickerContext};
use super::engine::{Engine, Link, Wanted};
use super::frame_stats::PageTiming;
use super::host_clipboard::{Change, Pasted};
use super::input::{PageInput, WindowCommand};
use super::native::{self, NativeEvent};
use super::outbox::Outbox;
use super::sessions::DesktopSessions;
use super::sound::{Sound, mute};
use super::status::{AppKey, DesktopStatus, Phase};
use super::transport::{Arrival, Reader, Writer};
use crate::link::DaemonLink;

/// Moving a window settles this long before the session looks at its screen.
const OUTPUT_CHECK_DELAY: Duration = Duration::from_millis(250);
/// How long a quit waits for Linux to end the session.
const QUIT_WAIT: Duration = Duration::from_secs(5);
/// How long the stream may take to say goodbye.
const CLOSE_WAIT: Duration = Duration::from_secs(3);
/// When the app quits there is less time.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(300);

/// What the commands and the shell ask of a session.
pub(super) enum Command {
    /// `desktop_open` again: bring the windows up, or have Linux show one.
    Open,
    /// The daemon wants the app seen (`desktop.wanted`): bring up the windows there are.
    /// Without any, Linux is asked to show one, which it does only if none is on its way.
    Raise,
    /// `desktop_close`: end the session as quitting it from one of its windows does.
    Quit,
    Attach {
        toplevel: WindowId,
        channel: Channel<InvokeResponseBody>,
        reply: oneshot::Sender<bool>,
    },
    FrameDone {
        toplevel: WindowId,
        id: WindowId,
        serial: u64,
        page: Option<PageTiming>,
    },
    Input {
        toplevel: WindowId,
        events: Vec<PageInput>,
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
    /// Paste what was copied in this Linux, if this computer's clipboard, now at `change`, has
    /// nothing newer; the answer says whether it was pasted.
    PasteOwn {
        toplevel: WindowId,
        change: Option<Change>,
        plain: bool,
        reply: oneshot::Sender<Result<bool, ApiError>>,
    },
    Paste {
        toplevel: WindowId,
        pasted: Pasted,
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
    Window {
        toplevel: WindowId,
        command: WindowCommand,
    },
    /// The toplevel's page can play the app's sound, from `channel`.
    SoundAttach {
        toplevel: WindowId,
        channel: Channel<InvokeResponseBody>,
    },
    /// The page took in the sound before `position`, heard `delay_ms` after it came there.
    SoundReport {
        toplevel: WindowId,
        position: u64,
        delay_ms: u32,
    },
    /// The mute button.
    SoundMute { muted: bool },
    /// The toplevel's page is loading again.
    PageGone { toplevel: WindowId },
    /// What the page's open picker `request` is about; `None` when it is not open there.
    PickerContext {
        toplevel: WindowId,
        request: u32,
        reply: oneshot::Sender<Option<PickerContext>>,
    },
    /// The picker lists a Linux folder.
    PickerLinuxList {
        toplevel: WindowId,
        request: u32,
        path: String,
        reply: ListingReply,
    },
    /// The person answered the picker: Linux paths, none when they cancelled.
    PickerAnswer {
        toplevel: WindowId,
        request: u32,
        folders: Vec<String>,
        reply: oneshot::Sender<Result<(), ApiError>>,
    },
}

pub(super) struct Started {
    pub(super) app: AppHandle,
    pub(super) link: DaemonLink,
    pub(super) key: AppKey,
    pub(super) number: u64,
    pub(super) reader: Reader,
    pub(super) writer: Writer,
    pub(super) commands: mpsc::Receiver<Command>,
    /// What it opens for.
    pub(super) wanted: Wanted,
}

enum End {
    Exited,
    /// The app is over in Linux, which still ends what it left.
    Leaving,
    Failed(ApiError),
    /// The person quit Claude Desktop.
    Quit,
    /// The app quits.
    Shutdown,
}

/// A toplevel's native window, and which one of it: events of an earlier one are stale.
struct Shown {
    window: WebviewWindow,
    generation: u64,
    /// Linux's size limits.
    limits: native::Limits,
    /// They changed while the window was maximized, full screen or minimized, and apply once it
    /// is back: on Windows, setting them takes a window out of those states.
    are_limits_held: bool,
}

struct Session {
    app: AppHandle,
    link: DaemonLink,
    instance: InstanceId,
    /// Which app of the account this is.
    kind: DesktopApp,
    number: u64,
    engine: Engine,
    outbox: Option<Outbox>,
    copies: copies::Copies,
    windows: HashMap<WindowId, Shown>,
    next_generation: u64,
    channels: HashMap<WindowId, Channel<InvokeResponseBody>>,
    events: mpsc::UnboundedSender<NativeEvent>,
    is_ready: bool,
    last_focused: Option<WindowId>,
    output_due: Option<Instant>,
    caret: super::caret::CaretRefresh,
    uploads: HashMap<u64, transfers::Pending>,
    next_upload: u64,
    listings: picker::Listings,
    /// Numbers of sent files, for the whole session.
    transfers: Arc<AtomicU32>,
    finished: mpsc::UnboundedSender<transfers::Finished>,
    /// What the app's bar above every window says.
    bar: bar::Bar,
    /// Which page plays the app's sound, on a channel of its own.
    sound: Sound<Channel<InvokeResponseBody>>,
}

pub(super) async fn run(started: Started) {
    let Started {
        app,
        link,
        key,
        number,
        mut reader,
        writer,
        mut commands,
        wanted,
    } = started;
    let (events, mut native_events) = mpsc::unbounded_channel();
    let (finished, mut uploads) = mpsc::unbounded_channel();
    let mut engine = Engine::for_app(key.app);
    if wanted.is_persons() {
        engine.opened(Instant::now());
    }
    let (written, mut copied) = mpsc::unbounded_channel();
    let copies = copies::Copies::start(app.clone(), link.clone(), written);
    let mut operators = operator::Operators::of(&app);
    let bar = bar::Bar::of(&app, operators.now());
    let mut session = Session {
        app,
        link,
        instance: key.instance,
        kind: key.app,
        number,
        engine,
        outbox: Some(Outbox::start(writer)),
        copies,
        windows: HashMap::new(),
        next_generation: 1,
        channels: HashMap::new(),
        events,
        is_ready: false,
        last_focused: None,
        output_due: None,
        caret: super::caret::CaretRefresh::default(),
        uploads: HashMap::new(),
        next_upload: 1,
        listings: picker::Listings::default(),
        transfers: Arc::new(AtomicU32::new(1)),
        finished,
        bar,
        sound: Sound::new(mute::is_muted(key)),
    };
    for link in wanted.links {
        session.take_link(link);
    }
    let end = session
        .pump(
            &mut reader,
            &mut commands,
            &mut native_events,
            &mut uploads,
            &mut copied,
            &mut operators,
        )
        .await;
    session.finish(end, &mut reader, &mut commands).await;
}

impl Session {
    async fn pump(
        &mut self,
        reader: &mut Reader,
        commands: &mut mpsc::Receiver<Command>,
        native_events: &mut mpsc::UnboundedReceiver<NativeEvent>,
        uploads: &mut mpsc::UnboundedReceiver<transfers::Finished>,
        copied: &mut mpsc::UnboundedReceiver<Option<Change>>,
        operators: &mut operator::Operators,
    ) -> End {
        loop {
            let output_due = self.output_due;
            let caret_due = self.caret.due_at();
            let quiet_at = self.sound.quiet_at();
            let wake_at = self.engine.wake_at(Instant::now());
            let end = tokio::select! {
                arrival = reader.next() => self.arrive(arrival),
                command = commands.recv() => match command {
                    Some(command) => self.command(command),
                    None => Some(End::Shutdown),
                },
                Some(event) = native_events.recv() => {
                    self.native_event(event);
                    None
                }
                Some(finished) = uploads.recv() => {
                    self.upload_finished(finished);
                    None
                }
                Some(change) = copied.recv() => {
                    self.engine.clipboard_is_at(change);
                    None
                }
                operator = operators.next() => {
                    self.operator_changed(operator);
                    None
                }
                () = sleep_until(output_due), if output_due.is_some() => {
                    self.output_due = None;
                    self.check_output();
                    None
                }
                () = sleep_until(caret_due), if caret_due.is_some() => {
                    if let Some(window) = self.caret.take_due().and_then(|id| self.window(id)) {
                        super::caret::refresh(&self.app, window);
                    }
                    None
                }
                () = sleep_until(quiet_at), if quiet_at.is_some() => {
                    self.sound_is_over();
                    None
                }
                () = sleep_until(wake_at), if wake_at.is_some() => {
                    self.engine.tick(Instant::now());
                    None
                }
            };
            let flushed = self.flush();
            if let Some(end) = end.or(flushed) {
                return end;
            }
            if self.engine.is_given_up() {
                tracing::info!(instance = %self.instance, app = %self.kind, "quitting a desktop app whose windows were all closed here");
                return End::Quit;
            }
        }
    }

    fn arrive(&mut self, arrival: Arrival) -> Option<End> {
        match arrival {
            Arrival::Progress(phase) => {
                self.report(DesktopStatus::starting(self.key(), Some(phase)))
            }
            Arrival::Installing(progress) => {
                self.report(DesktopStatus::installing(self.key(), progress));
            }
            Arrival::Ready => {
                self.is_ready = true;
                self.report(DesktopStatus::new(self.key(), Phase::Opening));
                let screen = native::output_near(&self.app, None);
                self.engine
                    .hello(screen, native::system_theme() == Theme::Dark);
            }
            Arrival::OpenUri(url) => self.take_link(Link {
                url,
                from_guest: false,
            }),
            Arrival::GuestUri(url) => self.take_link(Link {
                url,
                from_guest: true,
            }),
            Arrival::Bytes(bytes) => {
                if let Err(violation) = self.engine.receive_bytes(&bytes, Instant::now()) {
                    violation.log(&self.instance.to_string());
                    return Some(End::Failed(violation.to_error()));
                }
            }
            Arrival::Exit(status) => {
                tracing::info!(instance = %self.instance, ?status, "the desktop session ended");
                return Some(End::Exited);
            }
            // The app ran and the account stopped: it closes with Linux, and the account's
            // own status says if Linux failed.
            Arrival::Failed(error)
                if self.is_ready && error.code == ErrorCode::InstanceNotRunning =>
            {
                tracing::info!(instance = %self.instance, "the desktop session ended with Linux");
                return Some(End::Exited);
            }
            Arrival::Failed(error) => {
                tracing::info!(instance = %self.instance, code = %error.code, error = %error.message, "the desktop session failed");
                return Some(End::Failed(error));
            }
        }
        None
    }

    fn command(&mut self, command: Command) -> Option<End> {
        let now = Instant::now();
        match command {
            Command::Open => {
                self.engine.opened(now);
                self.open_again();
            }
            Command::Raise => {
                self.engine.opened(now);
                // Nobody clicked in this app: a helper has to become the active one.
                if !self.windows.is_empty() {
                    self.want_focus();
                }
                // Between Google Chrome's exit and the session's end there is no window.
                self.open_again();
            }
            Command::Quit => return Some(End::Quit),
            Command::Attach {
                toplevel,
                channel,
                reply,
            } => {
                let is_attached = self.windows.contains_key(&toplevel);
                if is_attached {
                    self.channels.insert(toplevel, channel);
                    self.engine.attach(toplevel, now);
                    self.show_bar(toplevel);
                    self.show_sound(toplevel);
                }
                let _ = reply.send(is_attached);
            }
            Command::FrameDone {
                toplevel,
                id,
                serial,
                page,
            } => self.engine.frame_drawn(toplevel, (id, serial), page, now),
            Command::Input {
                toplevel,
                events,
                reply,
            } => {
                let _ = reply.send(self.engine.input(toplevel, events, now));
            }
            Command::PasteOwn {
                toplevel,
                change,
                plain,
                reply,
            } => {
                let _ = reply.send(self.engine.paste_own_copy(toplevel, change, plain, now));
            }
            Command::Paste {
                toplevel,
                pasted,
                reply,
            } => {
                let _ = reply.send(self.paste(toplevel, pasted, now));
            }
            Command::Window {
                toplevel,
                command: WindowCommand::Close,
            } => self.engine.close_requested(toplevel, now),
            Command::Window {
                toplevel,
                command: WindowCommand::Minimize,
            } => self.engine.minimize(toplevel),
            Command::Window {
                command: WindowCommand::Quit,
                ..
            } => return Some(End::Quit),
            Command::SoundAttach { toplevel, channel } => self.sound_attached(toplevel, channel),
            Command::SoundReport {
                toplevel,
                position,
                delay_ms,
            } => self.sound_reported(toplevel, position, delay_ms),
            Command::SoundMute { muted } => self.sound_muted(muted),
            Command::PageGone { toplevel } => {
                self.channels.remove(&toplevel);
                self.sound_detached(toplevel);
                self.engine.detach(toplevel);
            }
            Command::PickerContext {
                toplevel,
                request,
                reply,
            } => {
                let _ = reply.send(self.picker_context(toplevel, request));
            }
            Command::PickerLinuxList {
                toplevel,
                request,
                path,
                reply,
            } => self.list_linux_folders(toplevel, request, path, reply),
            Command::PickerAnswer {
                toplevel,
                request,
                folders,
                reply,
            } => {
                let _ = reply.send(self.engine.chosen(toplevel, request, folders));
            }
        }
        None
    }

    fn take_link(&mut self, Link { url, from_guest }: Link) {
        let now = Instant::now();
        if from_guest {
            self.engine.guest_link(url, now);
        } else {
            let is_in_front = self.app_is_in_front();
            self.engine.link(url, is_in_front, now);
        }
    }

    fn key(&self) -> AppKey {
        AppKey::new(self.instance, self.kind)
    }

    fn report(&self, status: DesktopStatus) {
        self.sessions()
            .report(&self.app, self.key(), self.number, status);
    }

    fn sessions(&self) -> tauri::State<'_, DesktopSessions> {
        self.app.state::<DesktopSessions>()
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}
