//! `cm-desktop-display session`: the display, the app, and the link to this computer, from
//! the first `hello` to the end.

use std::ffi::OsString;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use calloop::EventLoop;
use cm_desktop_wire::{ToGuest, ToHost, VERSION};
use rustix::process::{Pid, Signal};
use wayland_protocols::wp::cursor_shape::v1::server::wp_cursor_shape_manager_v1::WpCursorShapeManagerV1;
use wayland_protocols::wp::fractional_scale::v1::server::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3::ZwpTextInputManagerV3;
use wayland_protocols::wp::viewporter::server::wp_viewporter::WpViewporter;
use wayland_protocols::xdg::activation::v1::server::xdg_activation_v1::XdgActivationV1;
use wayland_protocols::xdg::decoration::zv1::server::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
use wayland_protocols::xdg::shell::server::xdg_wm_base::XdgWmBase;
use wayland_protocols::xdg::xdg_output::zv1::server::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_server::protocol::{
    wl_compositor::WlCompositor, wl_data_device_manager::WlDataDeviceManager, wl_output::WlOutput,
    wl_seat::WlSeat, wl_shm::WlShm, wl_subcompositor::WlSubcompositor,
};
use wayland_server::{Display, DisplayHandle};

use crate::app_spec::AppKind;
use crate::args::Buttons;
use crate::linux::app::{self, App};
use crate::linux::host::{self, FromHost};
use crate::linux::output::Output;
use crate::linux::seat::Seat;
use crate::linux::state::{Ending, State};
use crate::linux::{clients, file_manager, folders, keyring, open_url, paste, reaper, sound};
use crate::scale::Scale;
use crate::screen::Screen;
use crate::stopping::{self, AppState, Ask, Stopping};

const HELLO_TIMEOUT: Duration = Duration::from_secs(30);
const SOCKET_NAME: &str = "wayland-0";

pub(crate) fn run(
    dir: &Path,
    kind: AppKind,
    buttons: Buttons,
    code_tab: Vec<(OsString, OsString)>,
) -> ExitCode {
    if let Err(error) = check_dir(dir) {
        eprintln!("cm-desktop-display: refusing the session folder: {error}");
        return ExitCode::from(1);
    }
    let code = match run_session(dir, kind, buttons, code_tab) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("cm-desktop-display: {error}");
            ExitCode::from(1)
        }
    };
    let _ = std::fs::remove_dir_all(dir);
    code
}

/// The launcher's folder: ours, and nobody else's to read.
fn check_dir(dir: &Path) -> std::io::Result<()> {
    let metadata = std::fs::symlink_metadata(dir)?;
    let is_private = metadata.is_dir()
        && metadata.uid() == rustix::process::getuid().as_raw()
        && metadata.permissions().mode() & 0o077 == 0;
    if is_private {
        Ok(())
    } else {
        Err(std::io::Error::other("not a private folder of this user"))
    }
}

fn run_session(
    dir: &Path,
    kind: AppKind,
    buttons: Buttons,
    code_tab: Vec<(OsString, OsString)>,
) -> std::io::Result<ExitCode> {
    reaper::adopt_orphans();
    if kind.spec().has_keyring {
        keyring::unlock(dir);
    }
    let mut event_loop: EventLoop<'static, State> =
        EventLoop::try_new().map_err(std::io::Error::other)?;
    let (host_sender, host_events) = calloop::channel::channel();
    let host = host::start(host_sender)?;
    host.send(&ToHost::Hello {
        version: VERSION,
        app_version: app::app_version(kind),
        sound: true,
    });
    if let Some(icon) = crate::app_icon::read(Path::new("/"), kind) {
        let message = ToHost::AppIcon {
            mime: "image/png".to_owned(),
        };
        host.send_with_payload(&message, &icon);
    }

    let display: Display<State> = Display::new().map_err(std::io::Error::other)?;
    let socket_path = dir.join(SOCKET_NAME);
    let env = app::session_env(dir, &socket_path);
    let sound_path = sound::socket_path(dir);
    let mut state = State::new(
        display,
        event_loop.handle(),
        host.clone(),
        Output::new(Scale::ONE, false, Screen::new(1440, 900, None)),
        Seat::new()?,
        // The Code tab's settings and the speaker go to the app alone, not to D-Bus-started
        // helpers.
        App::new(
            kind,
            env.iter()
                .cloned()
                .chain(code_tab)
                .chain([app::sound_env(&sound_path)])
                .collect(),
        ),
        paste::transfers_for(dir),
    );
    let hello = Arc::new(std::sync::Mutex::new(None));
    let hello_seen = Arc::clone(&hello);
    event_loop
        .handle()
        .insert_source(host_events, move |event, _, state| match event {
            calloop::channel::Event::Msg(FromHost::Message(message, payload)) => {
                let mut seen = hello_seen
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                match (&message, seen.is_some()) {
                    (ToGuest::Hello { version, .. }, false) if *version == VERSION => {
                        *seen = Some(message);
                    }
                    (_, true) => {
                        drop(seen);
                        state.handle_host(message, payload);
                    }
                    _ => {
                        eprintln!("cm-desktop-display: the first message was not a matching hello");
                        state.ending = Some(Ending::Failed);
                    }
                }
            }
            calloop::channel::Event::Msg(FromHost::Unsent(unsent)) => state.frame_unsent(unsent),
            calloop::channel::Event::Msg(FromHost::Broken(reason)) => {
                eprintln!("cm-desktop-display: ending the session: {reason}");
                state.ending = Some(Ending::Failed);
            }
            calloop::channel::Event::Msg(FromHost::Gone) | calloop::channel::Event::Closed => {
                state.ending.get_or_insert(Ending::HostGone);
            }
        })
        .map_err(|error| std::io::Error::other(error.error))?;

    let deadline = Instant::now() + HELLO_TIMEOUT;
    let is_dark = loop {
        if state.ending.is_some() {
            return Ok(finish(&mut event_loop, &mut state));
        }
        if let Some(ToGuest::Hello {
            scale,
            output_width,
            output_height,
            dark,
            frames_in_flight,
            scale_120,
            work_area,
            ..
        }) = hello.lock().map(|hello| hello.clone()).ok().flatten()
        {
            let is_fractional = scale_120.is_some();
            let scale = scale_120.map_or(Scale::whole(scale), Scale::from_120);
            let screen = Screen::new(output_width, output_height, work_area);
            state.output = Output::new(scale, is_fractional, screen);
            state.told.tell(scale, is_fractional);
            state.frames_in_flight = crate::in_flight::limit_from_hello(frames_in_flight);
            break dark;
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            eprintln!("cm-desktop-display: no hello from this computer");
            return Ok(ExitCode::from(1));
        };
        event_loop
            .dispatch(Some(left), &mut state)
            .map_err(std::io::Error::other)?;
    };

    create_globals(&state.handle, state.output.is_fractional);
    clients::listen(&event_loop, &mut state, &socket_path)?;
    let limit = open_url::limit();
    open_url::serve(&dir.join("open.sock"), host.clone(), limit.clone())?;
    folders::serve(&event_loop.handle(), &mut state);
    if let Err(error) = sound::start(&sound_path, host.clone(), Arc::clone(&state.heard)) {
        eprintln!("cm-desktop-display: the apps have no sound: {error}");
    }
    // Before the app starts: Electron decides once which way it shows files in a folder.
    let _file_manager = file_manager::serve(host.clone(), limit);
    app::update_activation_environment(&env);
    app::set_button_layout(buttons);
    app::set_color_scheme(is_dark);

    state.app.launch()?;
    state.collect_children();
    if kind.spec().has_lingering {
        state.watch_instances();
    }
    if kind == AppKind::Chrome {
        state.watch_chrome_start();
    }

    while state.ending.is_none() {
        event_loop
            .dispatch(None, &mut state)
            .map_err(std::io::Error::other)?;
        state.flush_clients();
    }
    Ok(finish(&mut event_loop, &mut state))
}

/// Fractional scales need both `wp_fractional_scale_v1` and `wp_viewporter`: an app told a
/// fractional scale shows its buffers through a viewport.
fn create_globals(handle: &DisplayHandle, is_fractional: bool) {
    handle.create_global::<State, WlCompositor, ()>(6, ());
    handle.create_global::<State, WlSubcompositor, ()>(1, ());
    handle.create_global::<State, WlShm, ()>(1, ());
    handle.create_global::<State, WlOutput, ()>(4, ());
    handle.create_global::<State, ZxdgOutputManagerV1, ()>(3, ());
    handle.create_global::<State, WlSeat, ()>(8, ());
    handle.create_global::<State, XdgWmBase, ()>(5, ());
    handle.create_global::<State, ZxdgDecorationManagerV1, ()>(1, ());
    handle.create_global::<State, ZwpTextInputManagerV3, ()>(1, ());
    handle.create_global::<State, WpCursorShapeManagerV1, ()>(1, ());
    handle.create_global::<State, WlDataDeviceManager, ()>(3, ());
    handle.create_global::<State, XdgActivationV1, ()>(1, ());
    if is_fractional {
        handle.create_global::<State, WpViewporter, ()>(1, ());
        handle.create_global::<State, WpFractionalScaleManagerV1, ()>(1, ());
    }
}

/// Stops the app and everything else the session started, keeping clients served while
/// they shut down, then lets the last messages out when this computer is still listening.
fn finish(event_loop: &mut EventLoop<'static, State>, state: &mut State) -> ExitCode {
    let ending = state.ending.unwrap_or(Ending::Failed);
    state.end_choosers();
    state.remember_main_windows();
    if matches!(ending, Ending::AppExited | Ending::Windowless) {
        state.host.flush(Duration::from_secs(2));
    }
    let spec = state.app.kind.spec();
    let app = match ending {
        Ending::AppExited => AppState::Exited,
        Ending::Windowless => AppState::Windowless,
        Ending::HostGone | Ending::Failed => AppState::Running,
    };
    stopping::stop(&mut Finishing { event_loop, state }, spec, app);
    state.transfers.remove_all();
    match ending {
        Ending::Failed => ExitCode::from(1),
        Ending::HostGone | Ending::AppExited | Ending::Windowless => ExitCode::SUCCESS,
    }
}

/// The session while it stops its app (`stopping`): the app's main processes are those of its
/// program.
struct Finishing<'a> {
    event_loop: &'a mut EventLoop<'static, State>,
    state: &'a mut State,
}

impl Finishing<'_> {
    fn main_processes(&self) -> Vec<(i32, u64)> {
        match &self.state.app.program {
            Some(program) => reaper::main_processes(program),
            None => Vec::new(),
        }
    }
}

impl Stopping for Finishing<'_> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn is_main_running(&mut self) -> bool {
        !self.main_processes().is_empty()
    }

    fn ask_main(&mut self, ask: Ask) {
        let signal = match ask {
            Ask::Quit => Signal::INT,
            Ask::Stop => Signal::TERM,
        };
        for (pid, _) in self.main_processes() {
            if let Some(pid) = Pid::from_raw(pid) {
                let _ = rustix::process::kill_process(pid, signal);
            }
        }
    }

    fn terminate_rest(&mut self) -> bool {
        reaper::signal_descendants(Signal::TERM)
    }

    fn has_rest(&mut self) -> bool {
        reaper::has_descendants()
    }

    fn kill_rest(&mut self) {
        reaper::kill_descendants();
    }

    fn serve(&mut self) {
        let _ = self
            .event_loop
            .dispatch(Some(Duration::from_millis(50)), self.state);
        self.state.flush_clients();
        self.state.reap();
    }
}
