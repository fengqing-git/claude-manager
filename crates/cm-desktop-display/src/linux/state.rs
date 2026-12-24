//! Everything the compositor knows, shared by the protocol handlers.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use calloop::{LoopHandle, RegistrationToken};
use cm_desktop_wire::ToHost;
use wayland_server::backend::{ClientId, ObjectId};
use wayland_server::protocol::wl_callback::WlCallback;
use wayland_server::{Display, DisplayHandle};

use crate::close_button::CloseButton;
use crate::closing::Closing;
use crate::input_queue::InputQueue;
use crate::linux::activation::Activation;
use crate::linux::app::App;
use crate::linux::clipboard::Clipboard;
use crate::linux::dnd::Drag;
use crate::linux::folders::Chooser;
use crate::linux::host::HostLink;
use crate::linux::lingering::Lingering;
use crate::linux::main_window::MainWindows;
use crate::linux::output::Output;
use crate::linux::repaint::Repaints;
use crate::linux::seat::Seat;
use crate::linux::surface::Surface;
use crate::linux::text_input::TextInputs;
use crate::linux::window::Windows;
use crate::presence::Presence;
use crate::scale::Told;
use crate::sound::serve::Listener;
use crate::transfers::Transfers;

/// Frame callbacks of surfaces nobody is looking at fire at about this rate.
const IDLE_TICK: Duration = Duration::from_millis(16);

pub(crate) struct State {
    pub display: Option<Display<State>>,
    pub handle: DisplayHandle,
    pub loop_handle: LoopHandle<'static, State>,
    pub host: HostLink,
    pub surfaces: HashMap<ObjectId, Surface>,
    pub windows: Windows,
    pub output: Output,
    /// The scales clients were told lately.
    pub told: Told,
    pub seat: Seat,
    pub clipboard: Clipboard,
    pub text_inputs: TextInputs,
    pub activation: Activation,
    pub app: App,
    pub ending: Option<Ending>,
    pub presence: Presence<ClientId>,
    pub closing: Closing,
    pub close_button: CloseButton,
    pub lingering: Lingering,
    pub drag: Drag,
    pub transfers: Transfers,
    pub main_windows: MainWindows,
    pub chooser: Chooser,
    pub repaints: Repaints,
    /// How many frames of a window may wait for this computer at once, as its hello allows.
    pub frames_in_flight: usize,
    pub input: InputQueue,
    /// When `input` is handed out next, and the timer for it.
    input_timer: Option<(Instant, RegistrationToken)>,
    /// What this computer says of hearing the apps, for the sound server.
    pub heard: Arc<Listener>,
    idle_callbacks: Vec<WlCallback>,
    is_tick_armed: bool,
    serial: u32,
}

/// Why the session is ending.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ending {
    /// This computer closed the channel: stop the app.
    HostGone,
    /// The app exited by itself.
    AppExited,
    /// The app runs on without a window (`closing`): stop it.
    Windowless,
    /// A broken message or a failure here.
    Failed,
}

impl State {
    pub fn new(
        display: Display<State>,
        loop_handle: LoopHandle<'static, State>,
        host: HostLink,
        output: Output,
        seat: Seat,
        app: App,
        transfers: Transfers,
    ) -> Self {
        let spec = app.kind.spec();
        Self {
            handle: display.handle(),
            display: Some(display),
            loop_handle,
            host,
            surfaces: HashMap::new(),
            windows: Windows::default(),
            output,
            told: Told::new(),
            seat,
            clipboard: Clipboard::default(),
            text_inputs: TextInputs::default(),
            activation: Activation::default(),
            close_button: CloseButton::new(app.buttons),
            app,
            ending: None,
            presence: Presence::new(spec.restart_grace),
            closing: Closing::new(spec.windowless_grace, spec.quits_with_last_window),
            lingering: Lingering::default(),
            drag: Drag::default(),
            transfers,
            main_windows: MainWindows::default(),
            chooser: Chooser::default(),
            repaints: Repaints::default(),
            frames_in_flight: 1,
            input: InputQueue::default(),
            input_timer: None,
            heard: Arc::default(),
            idle_callbacks: Vec::new(),
            is_tick_armed: false,
            serial: 0,
        }
    }

    pub fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    pub fn send(&self, message: &ToHost) {
        self.host.send(message);
    }

    /// Reads and handles every client's requests.
    pub fn dispatch_clients(&mut self) {
        let Some(mut display) = self.display.take() else {
            return;
        };
        if let Err(error) = display.dispatch_clients(self) {
            eprintln!("cm-desktop-display: dispatching clients failed: {error}");
        }
        self.display = Some(display);
    }

    pub fn flush_clients(&mut self) {
        if let Some(display) = self.display.as_mut() {
            let _ = display.flush_clients();
        }
    }

    /// Hands the app the input whose time has come, and comes back for the rest.
    pub fn hand_out_input(&mut self) {
        while let Some(message) = self.input.pop(Instant::now()) {
            self.obey(message, Vec::new());
        }
        let Some(due) = self.input.next_due() else {
            return;
        };
        // What came just now may be due before what the timer waits for.
        if let Some((armed, timer)) = self.input_timer {
            if armed <= due {
                return;
            }
            self.loop_handle.remove(timer);
        }
        let timer =
            self.loop_handle
                .insert_source(Timer::from_deadline(due), |_, _, state: &mut State| {
                    state.input_timer = None;
                    state.hand_out_input();
                    TimeoutAction::Drop
                });
        self.input_timer = timer.ok().map(|timer| (due, timer));
    }

    pub fn fire_callbacks(callbacks: Vec<WlCallback>) {
        let now = now_ms();
        for callback in callbacks {
            callback.done(now);
        }
    }

    /// Fires `callbacks` on the next idle tick: a surface no frame is waiting for still
    /// gets its callbacks, but not faster than a screen would refresh.
    pub fn defer_callbacks(&mut self, callbacks: Vec<WlCallback>) {
        if callbacks.is_empty() {
            return;
        }
        self.idle_callbacks.extend(callbacks);
        if self.is_tick_armed {
            return;
        }
        let armed = self.loop_handle.insert_source(
            Timer::from_duration(IDLE_TICK),
            |_, _, state: &mut State| {
                state.is_tick_armed = false;
                State::fire_callbacks(std::mem::take(&mut state.idle_callbacks));
                TimeoutAction::Drop
            },
        );
        self.is_tick_armed = armed.is_ok();
    }
}

/// A diagnostic line for tests, when `DESKTOP_DISPLAY_TRACE` is set (a guest-side name: the app
/// gate covers `CM_*` on the host): never content, only kinds
/// and sizes.
pub(crate) fn trace(line: &str) {
    static IS_ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *IS_ON.get_or_init(|| std::env::var_os("DESKTOP_DISPLAY_TRACE").is_some()) {
        eprintln!("cm-desktop-display: {line}");
    }
}

/// Event time in milliseconds of the monotonic clock, as Wayland clients expect.
pub(crate) fn now_ms() -> u32 {
    let now = rustix::time::clock_gettime(rustix::time::ClockId::Monotonic);
    (now.tv_sec as u64)
        .wrapping_mul(1000)
        .wrapping_add(now.tv_nsec as u64 / 1_000_000) as u32
}
