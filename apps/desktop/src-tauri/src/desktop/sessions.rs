//! The desktop sessions of all accounts, at most one of each app each, and which window belongs
//! to which.
//! Statuses go to the main window as `desktop-status`; a closed session leaves none behind, a
//! failed one keeps its status until the account opens again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_desktop_wire::WindowId;
use cm_model::DesktopApp;
use cm_proto::{ApiError, ErrorCode};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, watch};

use super::elsewhere;
use super::native::LABEL_PREFIX;
use super::session::{self, Command, Started};
use super::status::{self, AppKey, DesktopStatus, Phase};
use super::transport;
use crate::link::DaemonLink;
use crate::window;

pub(crate) const STATUS_EVENT: &str = "desktop-status";
/// Commands queued for a session before the pages wait.
const COMMAND_DEPTH: usize = 256;
/// How long quitting the app waits for sessions to say goodbye.
const SHUTDOWN_WAIT: Duration = Duration::from_millis(500);
/// How long `desktop_close` waits for a session to end. Its goodbye to the stream and Linux
/// ending Claude Desktop take seconds (`session::CLOSE_WAIT`, `QUIT_WAIT`); past this it is
/// stuck on its way out.
pub(crate) const CLOSE_LIMIT: Duration = Duration::from_secs(20);
/// How long opening an app waits for its last session to be over: a page wanted, or a pinned
/// taskbar icon clicked, right as the app quit opens it again rather than being lost.
const REOPEN_WAIT: Duration = Duration::from_secs(10);
/// A session that ends this soon after it was only raised for the daemon may have been on its
/// way out already: the daemon is asked whether the app is still wanted.
pub(crate) const RAISED_LATELY: Duration = Duration::from_secs(15);

pub(crate) struct DesktopSessions {
    inner: Mutex<Inner>,
    next_window: AtomicU32,
    next_session: AtomicU64,
    /// In a desktop helper (macOS), statuses go to its socket rather than to a main window.
    hosted: Option<watch::Sender<Option<DesktopStatus>>>,
}

#[derive(Default)]
struct Inner {
    sessions: HashMap<AppKey, Entry>,
    /// Window label to its session and toplevel.
    routes: HashMap<String, Route>,
    /// A helper's session was closed before it opened: it never opens.
    is_closed_early: bool,
}

struct Entry {
    /// Tells this session from a later one of the same account.
    number: u64,
    status: DesktopStatus,
    /// `None` once the session ended (a failed one keeps its entry for its status).
    commands: Option<mpsc::Sender<Command>>,
    /// Its windows are gone and it is saying goodbye to Linux.
    is_ending: bool,
    task: Option<JoinHandle<()>>,
    /// True once the session is over; dropped with an entry that closed.
    ended: watch::Sender<bool>,
    /// When the running session was last raised for the daemon (`show`).
    raised_at: Option<tokio::time::Instant>,
}

enum Opening {
    Running(mpsc::Sender<Command>),
    New(u64, mpsc::Receiver<Command>),
    /// The last session is still closing.
    Ending,
    /// A helper's account that was closed before it opened.
    Closed,
}

/// A desktop window's session.
#[derive(Clone)]
pub(super) struct Route {
    key: AppKey,
    number: u64,
    pub(super) toplevel: WindowId,
    commands: mpsc::Sender<Command>,
}

impl Route {
    /// Which app the window shows.
    pub(super) fn app(&self) -> DesktopApp {
        self.key.app
    }

    pub(super) async fn send(&self, command: Command) -> Result<(), ApiError> {
        self.commands
            .send(command)
            .await
            .map_err(|_| ApiError::not_found("desktop window", self.toplevel))
    }
}

impl DesktopSessions {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::default(),
            next_window: AtomicU32::new(1),
            next_session: AtomicU64::new(1),
            hosted: None,
        }
    }

    /// The sessions of a desktop helper, whose statuses go to `statuses`.
    #[cfg(target_os = "macos")]
    pub(crate) fn hosted(statuses: watch::Sender<Option<DesktopStatus>>) -> Self {
        Self {
            hosted: Some(statuses),
            ..Self::new()
        }
    }

    /// Opens the account's session of an app, or brings up the one already open.
    pub(super) async fn open(
        &self,
        app: &AppHandle,
        link: &DaemonLink,
        key: AppKey,
    ) -> Result<(), ApiError> {
        self.open_with(app, link, key, Command::Open).await
    }

    /// Opens the account's session of an app, or only raises the windows it has: the daemon
    /// wants it seen, which must never have the app open a window of its own. One still ending
    /// is waited for first, since what the app is wanted for waits in the daemon.
    pub(super) async fn show(
        &self,
        app: &AppHandle,
        link: &DaemonLink,
        key: AppKey,
    ) -> Result<(), ApiError> {
        self.until_over(key).await?;
        self.open_with(app, link, key, Command::Raise).await
    }

    /// As [`Self::open`], once a session of the app still ending is over.
    #[cfg(windows)]
    pub(super) async fn open_once_over(
        &self,
        app: &AppHandle,
        link: &DaemonLink,
        key: AppKey,
    ) -> Result<(), ApiError> {
        self.until_over(key).await?;
        self.open(app, link, key).await
    }

    /// Waits up to [`REOPEN_WAIT`] for a session of `key` on its way out to be over.
    async fn until_over(&self, key: AppKey) -> Result<(), ApiError> {
        let ending = self
            .lock()
            .sessions
            .get(&key)
            .filter(|entry| entry.is_ending)
            .map(|entry| entry.ended.subscribe());
        let Some(mut ended) = ending else {
            return Ok(());
        };
        tokio::time::timeout(REOPEN_WAIT, ended.wait_for(|over| *over))
            .await
            .map(|_| ())
            .map_err(|_| status::about(key.app, still_closing()))
    }

    /// Raises the windows of a session that runs; opens nothing. For a desktop helper, whose
    /// session is the one it started with.
    #[cfg(target_os = "macos")]
    pub(super) async fn raise(&self, key: AppKey) {
        let commands = self
            .lock()
            .sessions
            .get(&key)
            .and_then(|entry| entry.commands.clone());
        if let Some(commands) = commands {
            let _ = commands.send(Command::Raise).await;
        }
    }

    async fn open_with(
        &self,
        app: &AppHandle,
        link: &DaemonLink,
        key: AppKey,
        again: Command,
    ) -> Result<(), ApiError> {
        let (number, commands) = match self.begin(key) {
            Opening::Running(running) => {
                if matches!(again, Command::Raise) {
                    self.raised(key);
                }
                return running
                    .send(again)
                    .await
                    .map_err(|_| ApiError::disconnected());
            }
            Opening::New(number, commands) => (number, commands),
            Opening::Ending => return Err(status::about(key.app, still_closing())),
            Opening::Closed => return Ok(()),
        };
        self.emit(app, &DesktopStatus::starting(key, None));
        #[cfg(windows)]
        super::icon_store::prepare(app, key);
        let (reader, writer) = match transport::open(link.options(), key).await {
            Ok(opened) => opened,
            Err(error) => {
                tracing::info!(instance = %key.instance, app = %key.app, code = %error.code, "could not open the desktop app");
                let (status, error) = elsewhere::not_opened(key, &again, error);
                self.finish(app, key, number, status);
                return Err(error);
            }
        };
        let task = tauri::async_runtime::spawn(session::run(Started {
            app: app.clone(),
            link: link.clone(),
            key,
            number,
            reader,
            writer,
            commands,
        }));
        if let Some(entry) = self.lock().sessions.get_mut(&key)
            && entry.number == number
        {
            entry.task = Some(task);
        }
        Ok(())
    }

    /// The running session, or a new entry for the one about to start.
    fn begin(&self, key: AppKey) -> Opening {
        let mut inner = self.lock();
        if inner.is_closed_early {
            return Opening::Closed;
        }
        if inner
            .sessions
            .get(&key)
            .is_some_and(|entry| entry.is_ending)
        {
            return Opening::Ending;
        }
        let running = inner
            .sessions
            .get(&key)
            .and_then(|entry| entry.commands.clone());
        if let Some(running) = running {
            return Opening::Running(running);
        }
        let number = self.next_session.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = mpsc::channel(COMMAND_DEPTH);
        let entry = Entry {
            number,
            status: DesktopStatus::starting(key, None),
            commands: Some(sender),
            is_ending: false,
            task: None,
            ended: watch::Sender::new(false),
            raised_at: None,
        };
        inner.sessions.insert(key, entry);
        Opening::New(number, receiver)
    }

    /// Ends the session as quitting it from one of its windows does: its windows
    /// close, and Linux lets Claude Desktop quit by itself. Answers once the session is over;
    /// with none open there is nothing to do.
    pub(crate) async fn close(&self, key: AppKey) -> Result<(), ApiError> {
        let (commands, mut ended) = {
            let mut inner = self.lock();
            let Some(entry) = inner.sessions.get_mut(&key) else {
                drop(inner);
                self.close_early(key);
                return Ok(());
            };
            // The person closes it: nothing brings it back.
            entry.raised_at = None;
            (entry.commands.clone(), entry.ended.subscribe())
        };
        let over = async move {
            // A session already ending has closed its queue; it is waited for all the same.
            if let Some(commands) = commands {
                let _ = commands.send(Command::Quit).await;
            }
            // An error is an entry that closed and is gone, which is over too.
            let _ = ended.wait_for(|is_over| *is_over).await;
        };
        tokio::time::timeout(CLOSE_LIMIT, over)
            .await
            .map_err(|_| status::about(key.app, still_closing()))
    }

    /// A helper asked to close before its session opened (Claude Manager can reach it first):
    /// the session never opens, and the helper hears that it is over, so it quits.
    fn close_early(&self, key: AppKey) {
        let Some(statuses) = &self.hosted else {
            return;
        };
        {
            let mut inner = self.lock();
            if inner.sessions.contains_key(&key) {
                return;
            }
            inner.is_closed_early = true;
        }
        statuses.send_replace(Some(DesktopStatus::new(key, Phase::Closed)));
    }

    pub(crate) fn statuses(&self) -> Vec<DesktopStatus> {
        self.lock()
            .sessions
            .values()
            .map(|entry| entry.status.clone())
            .collect()
    }

    /// Forgets the refusal `key`'s last open ended with (`elsewhere`), which the person answered
    /// by leaving the app where it is; false when its status is another by now.
    pub(super) fn forget_refusal(&self, key: AppKey) -> bool {
        let mut inner = self.lock();
        let status = inner.sessions.get(&key).map(|entry| &entry.status);
        let error = status.and_then(|status| status.error.as_ref());
        let is_refused = error.is_some_and(elsewhere::is_marked);
        is_refused && inner.sessions.remove(&key).is_some()
    }

    /// The session of a desktop window.
    pub(super) fn route(&self, label: &str) -> Result<Route, ApiError> {
        self.lock()
            .routes
            .get(label)
            .cloned()
            .ok_or_else(|| ApiError::invalid_request("this window shows no desktop app"))
    }

    /// Names a new window of the session and routes its page to it; `None` once the session
    /// has ended.
    pub(super) fn add_route(&self, key: AppKey, number: u64, toplevel: WindowId) -> Option<String> {
        let mut inner = self.lock();
        let commands = inner
            .sessions
            .get(&key)
            .filter(|entry| entry.number == number)?
            .commands
            .clone()?;
        let label = format!(
            "{LABEL_PREFIX}{}",
            self.next_window.fetch_add(1, Ordering::Relaxed)
        );
        let route = Route {
            key,
            number,
            toplevel,
            commands,
        };
        inner.routes.insert(label.clone(), route);
        Some(label)
    }

    /// The labels of a session's windows.
    #[cfg(windows)]
    pub(super) fn labels_of(&self, key: AppKey) -> Vec<String> {
        self.lock()
            .routes
            .iter()
            .filter(|(_, route)| route.key == key)
            .map(|(label, _)| label.clone())
            .collect()
    }

    pub(super) fn remove_route(&self, label: &str) {
        self.lock().routes.remove(label);
    }

    /// A session's progress.
    pub(super) fn report(&self, app: &AppHandle, key: AppKey, number: u64, status: DesktopStatus) {
        {
            let mut inner = self.lock();
            let Some(entry) = inner
                .sessions
                .get_mut(&key)
                .filter(|entry| entry.number == number && entry.commands.is_some())
            else {
                return;
            };
            if entry.status == status {
                return;
            }
            entry.status = status.clone();
        }
        self.emit(app, &status);
    }

    /// A session started to end: it takes no more commands, its windows have no session,
    /// and opening the account again waits until it is over.
    pub(super) fn ending(&self, key: AppKey, number: u64) {
        let mut inner = self.lock();
        let Some(entry) = inner
            .sessions
            .get_mut(&key)
            .filter(|entry| entry.number == number)
        else {
            return;
        };
        entry.commands = None;
        entry.is_ending = true;
        inner
            .routes
            .retain(|_, route| !(route.key == key && route.number == number));
    }

    /// A session ended, closed or failed.
    pub(super) fn finish(&self, app: &AppHandle, key: AppKey, number: u64, status: DesktopStatus) {
        let was_raised = status.phase == Phase::Closed && self.was_raised_lately(key, number);
        if self.settle(key, number, status.clone()) {
            self.emit(app, &status);
            // A helper's own sessions leave that to Claude Manager, which sees the helper go.
            if was_raised && self.hosted.is_none() {
                super::wanted::check_again(app, key);
            }
        }
    }

    fn raised(&self, key: AppKey) {
        if let Some(entry) = self.lock().sessions.get_mut(&key) {
            entry.raised_at = Some(tokio::time::Instant::now());
        }
    }

    /// Whether the session was raised for the daemon just before it ended.
    fn was_raised_lately(&self, key: AppKey, number: u64) -> bool {
        self.lock()
            .sessions
            .get(&key)
            .filter(|entry| entry.number == number)
            .and_then(|entry| entry.raised_at)
            .is_some_and(|at| at.elapsed() < RAISED_LATELY)
    }

    /// Records how a session ended; false for one already replaced.
    fn settle(&self, key: AppKey, number: u64, status: DesktopStatus) -> bool {
        let mut inner = self.lock();
        if !inner
            .sessions
            .get(&key)
            .is_some_and(|entry| entry.number == number)
        {
            return false;
        }
        inner
            .routes
            .retain(|_, route| !(route.key == key && route.number == number));
        if let Some(entry) = inner.sessions.get(&key) {
            entry.ended.send_replace(true);
        }
        if status.phase == Phase::Closed {
            inner.sessions.remove(&key);
        } else if let Some(entry) = inner.sessions.get_mut(&key) {
            entry.status = status;
            entry.commands = None;
            entry.is_ending = false;
            entry.task = None;
        }
        true
    }

    /// A desktop window's page is loading (again). Queued at once, so it stays ahead of the
    /// new page's attach.
    pub(crate) fn page_started(&self, label: &str) {
        let Ok(route) = self.route(label) else {
            return;
        };
        let gone = Command::PageGone {
            toplevel: route.toplevel,
        };
        if let Err(mpsc::error::TrySendError::Full(gone)) = route.commands.try_send(gone) {
            tauri::async_runtime::spawn(async move {
                let _ = route.send(gone).await;
            });
        }
    }

    /// The app quits: every session's stream closes, so Linux stops Claude Desktop.
    pub(crate) fn shut_down(&self) {
        let tasks: Vec<JoinHandle<()>> = {
            let mut inner = self.lock();
            inner.routes.clear();
            inner
                .sessions
                .values_mut()
                .filter_map(|entry| {
                    entry.commands = None;
                    entry.task.take()
                })
                .collect()
        };
        if tasks.is_empty() {
            return;
        }
        // Each session sees its queue close and closes its stream.
        tauri::async_runtime::block_on(async {
            let _ = tokio::time::timeout(SHUTDOWN_WAIT, futures::future::join_all(tasks)).await;
        });
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // Every change leaves the maps consistent, even one a panic cut short.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl DesktopSessions {
    /// Only the main window hears these, or Claude Manager through a helper's socket.
    fn emit(&self, app: &AppHandle, status: &DesktopStatus) {
        if let Some(statuses) = &self.hosted {
            statuses.send_replace(Some(status.clone()));
            return;
        }
        emit_to_main(app, status);
    }
}

pub(super) fn still_closing() -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        "Claude Desktop is still closing in this account",
    )
}

/// Tells the main window how an account's desktop app is doing.
pub(super) fn emit_to_main(app: &AppHandle, status: &DesktopStatus) {
    if let Err(error) = app.emit_to(window::MAIN, STATUS_EVENT, status) {
        tracing::debug!(%error, "could not tell the window about the desktop app");
    }
}

#[cfg(test)]
#[path = "elsewhere/sessions_tests.rs"]
mod elsewhere_tests;

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;

    use super::*;

    #[test]
    fn opens_again_only_once_the_last_session_is_over() {
        let sessions = DesktopSessions::new();
        let key = AppKey::claude(InstanceId::generate());
        let Opening::New(number, _commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        assert!(matches!(sessions.begin(key), Opening::Running(_)));
        let label = sessions.add_route(key, number, 1).unwrap();
        assert!(sessions.route(&label).is_ok());
        sessions.ending(key, number);
        assert!(
            sessions.route(&label).is_err(),
            "its windows have no session"
        );
        assert!(matches!(sessions.begin(key), Opening::Ending));
        assert!(sessions.add_route(key, number, 2).is_none());
        assert!(sessions.settle(key, number, DesktopStatus::new(key, Phase::Closed)));
        assert!(sessions.statuses().is_empty());
        assert!(matches!(sessions.begin(key), Opening::New(..)));
    }

    #[tokio::test]
    async fn closing_quits_the_session_and_answers_once_it_is_over() {
        let sessions = std::sync::Arc::new(DesktopSessions::new());
        let key = AppKey::claude(InstanceId::generate());
        let Opening::New(number, mut commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        let session = std::sync::Arc::clone(&sessions);
        let quitting = tokio::spawn(async move {
            assert!(matches!(commands.recv().await, Some(Command::Quit)));
            session.ending(key, number);
            assert!(matches!(session.begin(key), Opening::Ending));
            session.settle(key, number, DesktopStatus::new(key, Phase::Closed));
        });
        sessions.close(key).await.unwrap();
        quitting.await.unwrap();
        assert!(sessions.statuses().is_empty());
        // Nothing open: nothing to wait for.
        sessions.close(key).await.unwrap();
    }

    #[tokio::test]
    async fn closing_a_failed_session_waits_for_nothing() {
        let sessions = DesktopSessions::new();
        let key = AppKey::claude(InstanceId::generate());
        let Opening::New(number, _commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        sessions.ending(key, number);
        let failed = DesktopStatus::failed(key, ApiError::disconnected());
        assert!(sessions.settle(key, number, failed.clone()));
        sessions.close(key).await.unwrap();
        assert_eq!(
            sessions.statuses(),
            [failed],
            "the failure stays to be read"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_stuck_on_its_way_out_is_still_closing() {
        let sessions = DesktopSessions::new();
        let key = AppKey::claude(InstanceId::generate());
        let Opening::New(_number, _commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        let error = sessions.close(key).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Busy);
    }

    #[tokio::test]
    async fn a_helper_closed_before_its_session_opens_never_opens_it() {
        let (statuses, heard) = watch::channel(None);
        let sessions = DesktopSessions {
            hosted: Some(statuses),
            ..DesktopSessions::new()
        };
        let key = AppKey::claude(InstanceId::generate());
        sessions.close(key).await.unwrap();
        assert_eq!(
            heard.borrow().clone(),
            Some(DesktopStatus::new(key, Phase::Closed)),
            "the helper hears it is over, and quits"
        );
        assert!(matches!(sessions.begin(key), Opening::Closed));
        assert!(sessions.statuses().is_empty());

        // In Claude Manager itself, closing nothing changes nothing.
        let sessions = DesktopSessions::new();
        sessions.close(key).await.unwrap();
        assert!(matches!(sessions.begin(key), Opening::New(..)));
    }

    #[test]
    fn keeps_a_failure_until_the_account_opens_again() {
        let sessions = DesktopSessions::new();
        let key = AppKey::claude(InstanceId::generate());
        let Opening::New(number, _commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        sessions.ending(key, number);
        let failed = DesktopStatus::failed(key, ApiError::disconnected());
        assert!(sessions.settle(key, number, failed.clone()));
        assert_eq!(sessions.statuses(), [failed]);
        assert!(!sessions.settle(key, number + 1, DesktopStatus::new(key, Phase::Closed)));
        assert!(matches!(sessions.begin(key), Opening::New(..)));
    }

    #[tokio::test(start_paused = true)]
    async fn showing_waits_for_a_session_on_its_way_out() {
        let sessions = std::sync::Arc::new(DesktopSessions::new());
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        // Nothing open, or one running: nothing to wait for.
        sessions.until_over(key).await.unwrap();
        let Opening::New(number, _commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        sessions.until_over(key).await.unwrap();
        sessions.ending(key, number);
        let session = std::sync::Arc::clone(&sessions);
        let over = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(2)).await;
            session.settle(key, number, DesktopStatus::new(key, Phase::Closed));
        });
        let started = tokio::time::Instant::now();
        sessions.until_over(key).await.unwrap();
        let waited = started.elapsed();
        assert!(
            waited >= Duration::from_secs(2) && waited < REOPEN_WAIT,
            "{waited:?}"
        );
        over.await.unwrap();
        assert!(matches!(sessions.begin(key), Opening::New(..)));
    }

    #[tokio::test(start_paused = true)]
    async fn showing_gives_up_on_a_session_stuck_on_its_way_out() {
        let sessions = DesktopSessions::new();
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        let Opening::New(number, _commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        sessions.ending(key, number);
        let error = sessions.until_over(key).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Busy);
        assert!(error.message.contains("Google Chrome"), "{}", error.message);
        // The other app of the account waits for nothing.
        sessions
            .until_over(AppKey::claude(key.instance))
            .await
            .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_that_ends_right_after_it_was_raised_is_checked_again() {
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        for (wait, expected) in [(Duration::ZERO, true), (RAISED_LATELY, false)] {
            let sessions = DesktopSessions::new();
            let Opening::New(number, _commands) = sessions.begin(key) else {
                panic!("a first session");
            };
            assert!(!sessions.was_raised_lately(key, number));
            sessions.raised(key);
            tokio::time::advance(wait).await;
            assert_eq!(sessions.was_raised_lately(key, number), expected);
            assert!(!sessions.was_raised_lately(key, number + 1), "a later one");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_session_the_person_closes_is_not_brought_back() {
        let sessions = std::sync::Arc::new(DesktopSessions::new());
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        let Opening::New(number, mut commands) = sessions.begin(key) else {
            panic!("a first session");
        };
        sessions.raised(key);
        let session = std::sync::Arc::clone(&sessions);
        let quitting = tokio::spawn(async move {
            assert!(matches!(commands.recv().await, Some(Command::Quit)));
            assert!(!session.was_raised_lately(key, number));
            session.ending(key, number);
            session.settle(key, number, DesktopStatus::new(key, Phase::Closed));
        });
        sessions.close(key).await.unwrap();
        quitting.await.unwrap();
    }

    #[test]
    fn keeps_the_two_apps_of_one_account_apart() {
        let sessions = DesktopSessions::new();
        let instance = InstanceId::generate();
        let claude = AppKey::claude(instance);
        let chrome = AppKey::new(instance, DesktopApp::Chrome);
        let Opening::New(first, _claude_commands) = sessions.begin(claude) else {
            panic!("a first session");
        };
        let Opening::New(second, _chrome_commands) = sessions.begin(chrome) else {
            panic!("a session of its own");
        };
        let claude_window = sessions.add_route(claude, first, 1).unwrap();
        let chrome_window = sessions.add_route(chrome, second, 1).unwrap();
        assert_eq!(
            sessions.route(&claude_window).unwrap().app(),
            DesktopApp::Claude
        );
        assert_eq!(
            sessions.route(&chrome_window).unwrap().app(),
            DesktopApp::Chrome
        );
        sessions.ending(chrome, second);
        assert!(sessions.route(&chrome_window).is_err());
        assert!(sessions.route(&claude_window).is_ok(), "the other stays up");
        assert!(sessions.settle(chrome, second, DesktopStatus::new(chrome, Phase::Closed)));
        assert_eq!(sessions.statuses(), [DesktopStatus::starting(claude, None)]);
    }
}
