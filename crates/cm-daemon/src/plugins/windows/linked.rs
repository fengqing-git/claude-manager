//! Linked windows: the app's own program once more, as a window onto the daemon a plugin leads
//! to. One waits here until a program takes it over ([`super::stream`]), and is open for as long
//! as that program keeps its connection.

use std::path::PathBuf;

use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::windows::{
    LINKED_CLOSED, LinkedClosed, LinkedOpened, NewEndpoint, OpenLinked, WindowEnd,
};
use cm_proto::LinkedWindow;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use super::endpoints::{self, Endpoint, Problem};
use super::{APP_LIMIT, Around, Run, State, Windows, line, no_app, stopping};
use crate::plugins::news::Keep;

/// Linked windows open at once, of all plugins.
const MOST: usize = 4;
/// How many of those that closed a plugin hears of when it subscribes only then.
const KEPT: usize = 8;

pub(super) struct Linked {
    pub(super) id: String,
    pub(super) plugin: String,
    pub(super) socket: PathBuf,
    phase: Phase,
}

enum Phase {
    /// No program took it over yet; `taken` hears which one does.
    Waiting {
        window: Box<LinkedWindow>,
        taken: oneshot::Sender<u32>,
    },
    /// Cancelling ends the program's connection, and so the window.
    Open(CancellationToken),
}

impl Linked {
    pub(super) fn is_waiting(&self) -> bool {
        matches!(self.phase, Phase::Waiting { .. })
    }

    pub(super) fn end(&self) {
        if let Phase::Open(ending) = &self.phase {
            ending.cancel();
        }
    }
}

/// A window its program took over.
pub(super) struct Taken {
    pub(super) window: LinkedWindow,
    pub(super) ending: CancellationToken,
}

impl State {
    fn check_room(&self) -> Result<(), ApiError> {
        if self.linked.len() < MOST {
            return Ok(());
        }
        Err(
            ApiError::unavailable(format!("at most {MOST} linked windows are open at once"))
                .with_app_code("too_many"),
        )
    }
}

impl Windows {
    /// `official.windows.newEndpoint`.
    pub(crate) fn new_endpoint(&self, run: &Run<'_>) -> Result<NewEndpoint, ApiError> {
        let around = self.around()?;
        let (address, dropped) = {
            let mut state = self.state();
            if run.ended.is_cancelled() {
                return Err(stopping());
            }
            let socket = loop {
                let socket = around.new_socket();
                let is_used = state.endpoints.has(&socket)
                    || state.linked.iter().any(|window| window.socket == socket)
                    || std::fs::symlink_metadata(&socket).is_ok();
                if !is_used {
                    break socket;
                }
            };
            let endpoint = Endpoint::new(run.plugin, socket).map_err(|error| {
                ApiError::internal(format!("the endpoint has no address: {error}"))
            })?;
            let address = endpoint.address.clone();
            (address, state.endpoints.add(endpoint))
        };
        endpoints::remove(dropped);
        Ok(NewEndpoint {
            endpoint: address,
            protocol: cm_proto::PROTOCOL_VERSION,
        })
    }

    /// `official.windows.openLinked`: answers once a program took the window over.
    pub(crate) async fn open_linked(
        &self,
        run: &Run<'_>,
        ask: OpenLinked,
    ) -> Result<LinkedOpened, ApiError> {
        let around = self.around()?;
        let endpoint = self
            .state()
            .endpoints
            .take(run.plugin, &ask.endpoint)
            .ok_or_else(|| {
                ApiError::invalid("not an endpoint this plugin was given for a window, or no more")
                    .with_app_code("endpoint_unknown")
            })?;
        let opened = self.open_at(around.as_ref(), run, &endpoint, &ask).await;
        if opened.is_err() {
            let mut state = self.state();
            if run.ended.is_cancelled() {
                drop(state);
                endpoints::remove(vec![endpoint.socket]);
            } else {
                state.endpoints.give_back(endpoint);
            }
        }
        opened
    }

    async fn open_at(
        &self,
        around: &dyn Around,
        run: &Run<'_>,
        endpoint: &Endpoint,
        ask: &OpenLinked,
    ) -> Result<LinkedOpened, ApiError> {
        let title = line("title", &ask.title)?;
        let banner_label = line("bannerLabel", &ask.banner_label)?;
        self.state().check_room()?;
        endpoints::check(&endpoint.socket, run.process)
            .await
            .map_err(|problem| match problem {
                Problem::Missing => ApiError::unavailable("nobody listens at the endpoint")
                    .with_app_code("endpoint_missing"),
                Problem::Foreign => {
                    ApiError::denied("something else than the plugin listens at the endpoint")
                        .with_app_code("endpoint_refused")
                }
            })?;
        let (Some(process), Some(socket)) = (run.process, endpoint.socket.to_str()) else {
            return Err(ApiError::internal("the endpoint can't be named"));
        };
        let (appearance, language) = around.look();
        let window = LinkedWindow {
            endpoint: socket.to_owned(),
            server_pid: process.pid,
            plugin: run.plugin.to_owned(),
            name: run.name.to_owned(),
            icon: around.icon(run.plugin).await,
            title,
            banner_label,
            appearance,
            language,
        };
        let id = super::new_id();
        let (taken, mut pid) = oneshot::channel();
        {
            let mut state = self.state();
            if run.ended.is_cancelled() {
                return Err(stopping());
            }
            state.check_room()?;
            state.linked.push(Linked {
                id: id.clone(),
                plugin: run.plugin.to_owned(),
                socket: endpoint.socket.clone(),
                phase: Phase::Waiting {
                    window: Box::new(window),
                    taken,
                },
            });
            self.show(&state);
        }
        let taking_over = async {
            if self.has_app(around).await {
                (&mut pid).await.ok()
            } else {
                None
            }
        };
        tokio::select! {
            biased;
            taken = tokio::time::timeout(APP_LIMIT, taking_over) => {
                if let Ok(Some(pid)) = taken {
                    return Ok(LinkedOpened { id, pid });
                }
            }
            () = run.ended.cancelled() => return Err(stopping()),
        }
        {
            let mut state = self.state();
            // Taken over at the last moment, under this very lock.
            if let Ok(pid) = pid.try_recv() {
                return Ok(LinkedOpened { id, pid });
            }
            let before = state.linked.len();
            state.linked.retain(|window| window.id != id);
            if state.linked.len() < before {
                self.show(&state);
            }
        }
        if run.ended.is_cancelled() {
            return Err(stopping());
        }
        tracing::info!(
            plugin = run.slug,
            "no program of the app took a linked window over"
        );
        Err(no_app())
    }

    /// The program `pid` takes the window `id` over, if nobody did yet.
    pub(super) fn take(&self, id: &str, pid: u32) -> Option<Taken> {
        let mut state = self.state();
        let at = state
            .linked
            .iter()
            .position(|window| window.id == id && window.is_waiting())?;
        let ending = CancellationToken::new();
        let phase = Phase::Open(ending.clone());
        let Phase::Waiting { window, taken } =
            std::mem::replace(&mut state.linked[at].phase, phase)
        else {
            return None;
        };
        let is_taken = taken.send(pid).is_ok();
        if !is_taken {
            state.linked.remove(at);
        }
        self.show(&state);
        is_taken.then(|| Taken {
            window: *window,
            ending,
        })
    }

    /// An open window's connection ended. Nothing is left to do for one that was ended here.
    pub(super) fn linked_gone(&self, id: &str, reason: WindowEnd) {
        let gone = {
            let mut state = self.state();
            let Some(at) = state.linked.iter().position(|window| window.id == id) else {
                return;
            };
            let gone = state.linked.remove(at);
            let closed = LinkedClosed {
                id: gone.id.clone(),
                reason,
            };
            let keep = Keep {
                about: id,
                most: KEPT,
            };
            self.news.tell(&gone.plugin, LINKED_CLOSED, keep, &closed);
            gone
        };
        gone.end();
        tracing::info!(?reason, "a linked window closed");
        endpoints::remove(vec![gone.socket]);
    }

    /// `official.windows.close`.
    pub(crate) fn close_linked(&self, run: &Run<'_>, id: &str) -> Result<(), ApiError> {
        let owner = self
            .state()
            .linked
            .iter()
            .find(|window| window.id == id && !window.is_waiting())
            .map(|window| window.plugin.clone());
        match owner {
            Some(owner) if owner != run.plugin => {
                Err(ApiError::not_found("no linked window of this plugin"))
            }
            Some(_) => {
                self.linked_gone(id, WindowEnd::ByPlugin);
                Ok(())
            }
            None => Ok(()),
        }
    }
}
