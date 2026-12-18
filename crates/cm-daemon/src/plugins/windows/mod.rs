//! Windows the app opens for native plugins of Claude Manager's own developer
//! (`docs/plugins.md`): linked windows ([`linked`]), each onto a daemon the plugin leads to
//! through an endpoint named here ([`endpoints`]), and small floating ones that show a page of
//! the plugin above everything else ([`floating`]). What should be open is kept here; the app's
//! shell follows the list (`plugin.windows`) and opens and closes the windows.
//!
//! Everything here lasts as long as one run of the plugin's program.

pub(super) mod calls;
mod daemon;
mod endpoints;
mod floating;
mod linked;
pub(crate) mod stream;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use cm_model::plain_text::{is_blank, plain_line, quotable_line};
use cm_model::{Appearance, LanguagePreference};
use cm_platform::ProcessIdentity;
use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::windows::{FLOATING_CLOSED, LINKED_CLOSED};
use cm_proto::{ClientKind, ClosedFloatingWindow, LinkedWindowTarget, PluginImage, PluginWindows};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

pub(crate) use self::daemon::DaemonAround;
use self::endpoints::Endpoints;
use self::floating::Floating;
pub(crate) use self::floating::FloatingPage;
use self::linked::Linked;
use super::Plugins;
use super::news::News;

/// How long nobody may listen for the app before another one is started: one that starts or
/// connects again rarely takes longer, and a second one only hands over to it.
const APP_PATIENCE: Duration = Duration::from_secs(1);
/// How long the app may take to show what was asked for, or to come back.
const APP_LIMIT: Duration = Duration::from_secs(30);
const MAX_TEXT_CHARS: usize = 80;

/// What the windows need of the daemon around them.
#[async_trait]
pub(crate) trait Around: Send + Sync + 'static {
    /// Where a new endpoint's socket goes.
    fn new_socket(&self) -> PathBuf;
    /// Tells the app's shell what should be open.
    fn show(&self, windows: PluginWindows);
    /// How many windows of the app on this computer listen to the daemon.
    fn listening(&self) -> watch::Receiver<usize>;
    /// Opens the app out of the way; whether it could.
    async fn open_app(&self) -> bool;
    fn look(&self) -> (Appearance, LanguagePreference);
    async fn icon(&self, plugin: &str) -> Option<PluginImage>;
}

/// One run of a plugin's program, which asks for a window.
pub(crate) struct Run<'a> {
    /// The plugin's id in the store.
    pub(crate) plugin: &'a str,
    pub(crate) slug: &'a str,
    /// In the app's language.
    pub(crate) name: &'a str,
    /// The program itself, when the system could tell.
    pub(crate) process: Option<&'a ProcessIdentity>,
    /// Cancelled once the program has ended.
    pub(crate) ended: &'a CancellationToken,
}

#[derive(Default)]
struct State {
    endpoints: Endpoints,
    linked: Vec<Linked>,
    floating: Vec<Floating>,
}

impl State {
    fn list(&self) -> PluginWindows {
        PluginWindows {
            linked: self
                .linked
                .iter()
                .filter(|window| window.is_waiting())
                .map(|window| LinkedWindowTarget {
                    id: window.id.clone(),
                })
                .collect(),
            floating: self
                .floating
                .iter()
                .map(|floating| floating.window.clone())
                .collect(),
        }
    }
}

pub(crate) struct Windows {
    /// Where plugins hear that their windows closed.
    news: Arc<News>,
    around: OnceLock<Arc<dyn Around>>,
    state: Mutex<State>,
}

impl Windows {
    pub(super) fn new(news: Arc<News>) -> Self {
        Self {
            news,
            around: OnceLock::new(),
            state: Mutex::default(),
        }
    }

    /// Gives the windows their way to the app, once the daemon is whole.
    pub(crate) fn attach(&self, around: Arc<dyn Around>) {
        let _ = self.around.set(around);
    }

    fn around(&self) -> Result<Arc<dyn Around>, ApiError> {
        self.around.get().cloned().ok_or_else(stopping)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change is whole before the lock is let go.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `plugin.windows`.
    pub(crate) fn list(&self) -> PluginWindows {
        self.state().list()
    }

    /// Tells the app's shell of a change, still under its lock: the last list the shell hears
    /// is the newest.
    fn show(&self, state: &State) {
        if let Some(around) = self.around.get() {
            around.show(state.list());
        }
    }

    /// Whether the app is there to show something, or on its way.
    async fn has_app(&self, around: &dyn Around) -> bool {
        let mut listening = around.listening();
        let is_there = listening.wait_for(|count| *count > 0);
        if matches!(
            tokio::time::timeout(APP_PATIENCE, is_there).await,
            Ok(Ok(_))
        ) {
            return true;
        }
        around.open_app().await
    }

    /// The plugin's program ended, for whatever reason: its windows go, and nobody is left to
    /// tell. Whoever still opens one for that run finds it ended ([`Run::ended`]).
    pub(crate) fn run_ended(&self, plugin: &str) {
        let sockets = {
            let mut state = self.state();
            let mut sockets = state.endpoints.forget_all_of(plugin);
            let linked: Vec<Linked> = state
                .linked
                .extract_if(.., |window| window.plugin == plugin)
                .collect();
            let floating: Vec<Floating> = state
                .floating
                .extract_if(.., |floating| floating.window.plugin == plugin)
                .collect();
            if linked.iter().any(Linked::is_waiting) || !floating.is_empty() {
                self.show(&state);
            }
            for event in [LINKED_CLOSED, FLOATING_CLOSED] {
                self.news.forget(plugin, event, None);
            }
            for window in linked {
                window.end();
                sockets.push(window.socket);
            }
            for floating in floating {
                floating.gone.cancel();
            }
            sockets
        };
        endpoints::remove(sockets);
    }
}

/// `plugin.windowClosed`, for the app's own windows alone.
pub(crate) fn floating_gone(
    plugins: &Plugins,
    client: ClientKind,
    closed: &ClosedFloatingWindow,
) -> Result<(), cm_proto::ApiError> {
    if client != ClientKind::Gui {
        return Err(cm_proto::ApiError::invalid_request(
            "only the app says what became of a window of it",
        ));
    }
    plugins.windows().floating_gone(closed);
    Ok(())
}

/// A window's id, new for each.
fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn stopping() -> ApiError {
    ApiError::unavailable("the plugin or the daemon is stopping")
}

fn no_app() -> ApiError {
    ApiError::unavailable("the app could not be opened, or did not show the window in time")
        .with_app_code("app_unreachable")
}

/// `text` as one plain line of 1 to [`MAX_TEXT_CHARS`] characters, with more to read in it than
/// quotation marks, which the app takes out of a name it quotes.
fn line(field: &str, text: &str) -> Result<String, ApiError> {
    let invalid = || {
        ApiError::invalid(format!("{field} has 1 to {MAX_TEXT_CHARS} characters"))
            .with_param("field", field)
    };
    if text.chars().count() > MAX_TEXT_CHARS {
        return Err(invalid());
    }
    let line = plain_line(text, MAX_TEXT_CHARS);
    if is_blank(&quotable_line(&line, MAX_TEXT_CHARS)) {
        return Err(invalid());
    }
    Ok(line)
}

#[cfg(test)]
pub(super) mod testing;
#[cfg(test)]
mod tests;
