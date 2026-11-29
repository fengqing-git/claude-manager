//! Wayland clients coming and going, and what that says about the app: it is here while a
//! client started by this session is connected, and survives restarting itself.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use calloop::generic::Generic;
use calloop::timer::{TimeoutAction, Timer};
use calloop::{EventLoop, Interest, Mode, PostAction};
use cm_desktop_wire::ToHost;
use wayland_server::ListeningSocket;
use wayland_server::backend::{ClientData, ClientId, DisconnectReason};

use crate::linux::reaper;
use crate::linux::state::{Ending, State};

const MAX_CLIENTS: usize = 32;
const COLLECT_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

struct ClientState {
    count: Arc<AtomicUsize>,
    gone: Mutex<calloop::channel::Sender<ClientId>>,
}

impl ClientData for ClientState {
    fn disconnected(&self, client: ClientId, _: DisconnectReason) {
        self.count.fetch_sub(1, Ordering::Relaxed);
        if let Ok(gone) = self.gone.lock() {
            let _ = gone.send(client);
        }
    }
}

/// Serves the Wayland socket at `path` and the clients that connect to it.
pub(crate) fn listen(
    event_loop: &EventLoop<'static, State>,
    state: &mut State,
    path: &Path,
) -> std::io::Result<()> {
    let socket = ListeningSocket::bind_absolute(path.to_owned()).map_err(std::io::Error::other)?;
    let (gone, departures) = calloop::channel::channel();
    let handle = event_loop.handle();
    handle
        .insert_source(departures, |event, _, state| {
            if let calloop::channel::Event::Msg(client) = event {
                state.client_gone(&client);
            }
        })
        .map_err(|error| std::io::Error::other(error.error))?;
    let count = Arc::new(AtomicUsize::new(0));
    handle
        .insert_source(
            Generic::new(socket, Interest::READ, Mode::Level),
            move |_, socket, state| {
                while let Ok(Some(stream)) = socket.accept() {
                    if count.load(Ordering::Relaxed) >= MAX_CLIENTS {
                        eprintln!("cm-desktop-display: too many Wayland clients");
                        continue;
                    }
                    let data = Arc::new(ClientState {
                        count: Arc::clone(&count),
                        gone: Mutex::new(gone.clone()),
                    });
                    if let Ok(client) = state.handle.insert_client(stream, data) {
                        count.fetch_add(1, Ordering::Relaxed);
                        let is_app = client
                            .get_credentials(&state.handle)
                            .is_ok_and(|credentials| reaper::is_descendant(credentials.pid));
                        if is_app {
                            state.presence.connected(client.id());
                        }
                    }
                }
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| std::io::Error::other(error.error))?;
    let poll = state
        .display
        .as_mut()
        .map(|display| display.backend().poll_fd().try_clone_to_owned())
        .ok_or_else(|| std::io::Error::other("no display"))??;
    handle
        .insert_source(
            Generic::new(poll, Interest::READ, Mode::Level),
            |_, _, state| {
                state.dispatch_clients();
                Ok(PostAction::Continue)
            },
        )
        .map_err(|error| std::io::Error::other(error.error))?;
    Ok(())
}

impl State {
    fn client_gone(&mut self, client: &ClientId) {
        self.reap();
        if let Some(deadline) = self.presence.disconnected(client, Instant::now()) {
            self.check_presence_at(deadline);
        }
    }

    /// Collects children every second: the first main process's exit says the app quit or
    /// restarts itself; anything else (orphans the app left behind) is only collected.
    pub fn collect_children(&mut self) {
        let armed = self.loop_handle.insert_source(
            Timer::from_duration(COLLECT_EVERY),
            |_, _, state: &mut State| {
                state.reap();
                TimeoutAction::ToDuration(COLLECT_EVERY)
            },
        );
        if armed.is_err() {
            eprintln!("cm-desktop-display: cannot collect exited processes");
        }
    }

    pub fn reap(&mut self) {
        for (pid, code) in reaper::reap_all() {
            if self.app.first == Some(pid) {
                self.app.first = None;
                self.app_exited(code);
            }
        }
    }

    /// The first main process of the app exited (it may be restarting itself).
    fn app_exited(&mut self, code: Option<i32>) {
        if let Some(deadline) = self.presence.main_exited(code, Instant::now()) {
            self.check_presence_at(deadline);
        }
    }

    fn check_presence_at(&mut self, deadline: Instant) {
        let armed = self.loop_handle.insert_source(
            Timer::from_deadline(deadline),
            |_, _, state: &mut State| {
                if state.ending.is_none() && state.presence.is_gone(Instant::now()) {
                    let code = state.presence.exit_code();
                    state.send(&ToHost::Exited { code });
                    state.ending = Some(Ending::AppExited);
                }
                TimeoutAction::Drop
            },
        );
        if armed.is_err() {
            eprintln!("cm-desktop-display: cannot time the app's restart");
        }
    }
}
