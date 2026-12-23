//! In Claude Manager: the accounts' desktop apps that run in helpers. Opening one starts its
//! helper, or brings the running one forward; one the daemon wants seen (`desktop.wanted`) is
//! started or only raised; closing one has the helper end its session and quit. The helper's statuses reach the main window as `desktop-status`, like those of a
//! session in this process. A helper outlives Claude Manager, so at launch Claude Manager finds
//! the ones already running in `run/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::{DesktopApp, Language};
use cm_proto::{ApiError, ErrorCode};
use tauri::{AppHandle, Manager};
use tokio::io::AsyncRead;
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Notify, mpsc, watch};

use super::protocol::{self, FromHelper, FromMain, Lines};
use super::{appkit, is_socket_name, launch, socket_path};
use crate::desktop::elsewhere::is_marked;
use crate::desktop::sessions::{CLOSE_LIMIT, RAISED_LATELY, emit_to_main, still_closing};
use crate::desktop::status::{self, AppKey, DesktopStatus, Phase};

/// How long a starting helper may take to answer on its socket.
const START_WAIT: Duration = Duration::from_secs(15);
const RETRY_DELAY: Duration = Duration::from_millis(100);
/// How long a helper may take to say hello.
const HELLO_WAIT: Duration = Duration::from_secs(3);
/// How long a helper may take to hear whether the daemon lets it open its app.
const ADMISSION_WAIT: Duration = Duration::from_secs(15);
/// How long a helper may take to quit once it told Claude Manager how its session ended: it
/// quits 200 ms after that while Claude Manager is connected (`server::end_with_the_session`).
const HELPER_EXIT_WAIT: Duration = Duration::from_secs(5);
/// `reason` of the error when a helper went away without saying its session ended, as one
/// from before `close` drops the connection it can't read and keeps its windows.
const HELPER_LEFT: &str = "desktop_helper_left";

pub(crate) struct DesktopHelpers {
    /// Each app's helper bundle, where there is one.
    claude: Option<PathBuf>,
    chrome: Option<PathBuf>,
    run_dir: Option<PathBuf>,
    inner: Mutex<HashMap<AppKey, Entry>>,
    /// Some entry changed: a helper connected, reported, failed or went away.
    changed: Notify,
}

struct Entry {
    status: DesktopStatus,
    /// `None` while the helper starts, and for one that failed (kept for its status).
    connection: Option<Connection>,
    is_starting: bool,
    /// When the running helper was last raised for the daemon.
    raised_at: Option<tokio::time::Instant>,
}

/// Where closing an account's desktop app stands.
enum Closing {
    /// Its helper is gone, or failed and stays only for its status.
    Over,
    Connected(Connection),
    /// Its helper is starting and not reachable yet.
    Starting,
}

#[derive(Clone)]
struct Connection {
    process: Option<i32>,
    commands: mpsc::Sender<FromMain>,
    /// Once the socket is over: whether the helper said how its session ended first.
    ended: watch::Receiver<Option<bool>>,
}

impl DesktopHelpers {
    pub(crate) fn new(run_dir: Option<PathBuf>) -> Self {
        let bundle = |app| {
            let bundle = launch::helper_bundle(app);
            if bundle.is_none() {
                tracing::info!(%app, "no desktop helper; the desktop app runs in this process");
            }
            bundle
        };
        Self {
            claude: bundle(DesktopApp::Claude),
            chrome: bundle(DesktopApp::Chrome),
            run_dir,
            inner: Mutex::default(),
            changed: Notify::new(),
        }
    }

    fn bundle(&self, app: DesktopApp) -> Option<&PathBuf> {
        match app {
            DesktopApp::Claude => self.claude.as_ref(),
            DesktopApp::Chrome => self.chrome.as_ref(),
        }
    }

    /// Whether `app` runs in helpers here.
    pub(crate) fn is_available(&self, app: DesktopApp) -> bool {
        self.bundle(app).is_some() && self.run_dir.is_some()
    }

    pub(crate) fn statuses(&self) -> Vec<DesktopStatus> {
        self.lock()
            .values()
            .map(|entry| entry.status.clone())
            .collect()
    }

    /// Forgets the refusal a helper of `key` failed with (`elsewhere`), which the person answered
    /// by leaving the app where it is; false when its status is another by now.
    pub(crate) fn forget_refusal(&self, key: AppKey) -> bool {
        let mut inner = self.lock();
        let is_refused = inner.get(&key).is_some_and(|entry| {
            entry.connection.is_none()
                && entry.status.phase == Phase::Failed
                && entry.status.error.as_ref().is_some_and(is_marked)
        });
        is_refused && inner.remove(&key).is_some()
    }

    /// Opens the app in its helper, or brings the running one forward.
    pub(crate) async fn open(
        &self,
        app: &AppHandle,
        key: AppKey,
        language: Language,
    ) -> Result<(), ApiError> {
        self.open_with(app, key, language, FromMain::Open).await
    }

    /// Starts the app's helper, or only raises the windows of the running one: the daemon wants
    /// it seen, which must never have the app open a window of its own.
    pub(crate) async fn show(
        &self,
        app: &AppHandle,
        key: AppKey,
        language: Language,
    ) -> Result<(), ApiError> {
        self.open_with(app, key, language, FromMain::Raise).await
    }

    async fn open_with(
        &self,
        app: &AppHandle,
        key: AppKey,
        language: Language,
        running: FromMain,
    ) -> Result<(), ApiError> {
        let (Some(bundle), Some(run_dir)) = (self.bundle(key.app).cloned(), self.run_dir.clone())
        else {
            return Err(ApiError::internal("there is no desktop helper"));
        };
        let socket = socket_path(&run_dir, key)
            .ok_or_else(|| ApiError::internal("the desktop helper's socket path is too long"))?;
        if let Some(connection) = self.running(key).await {
            return self.bring_forward(app, key, &connection, running).await;
        }
        if !self.mark_starting(key) {
            return Ok(());
        }
        // A helper from before Claude Manager started, not found yet.
        if let Ok(connection) = self.connect(app, &socket, Some(key)).await {
            return self.bring_forward(app, key, &connection, running).await;
        }
        self.report(app, DesktopStatus::starting(key, None));
        let started = async {
            launch::launch(&bundle, key, language)?;
            self.connect_while_starting(app, &socket, key).await
        };
        match started.await {
            Ok(_) => Ok(()),
            Err(error) => {
                self.fail(app, key, error.clone());
                Err(error)
            }
        }
    }

    /// Waits for the daemon to let the helper of `key` open its app, and answers its refusal: a
    /// helper started just now asks only once it answered on its socket. One still waiting
    /// after [`ADMISSION_WAIT`] counts as let in; it says how it goes as ever.
    pub(crate) async fn admission(&self, key: AppKey) -> Result<(), ApiError> {
        let decided = async {
            loop {
                let changed = self.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                let status = self.lock().get(&key).map(|entry| entry.status.clone());
                match status {
                    Some(status) if status.phase == Phase::Failed => {
                        return Err(status.error.unwrap_or_else(ApiError::disconnected));
                    }
                    Some(status)
                        if status.phase == Phase::Starting && status.boot_phase.is_none() =>
                    {
                        changed.await;
                    }
                    _ => return Ok(()),
                }
            }
        };
        tokio::time::timeout(ADMISSION_WAIT, decided)
            .await
            .unwrap_or(Ok(()))
    }

    /// Makes the helper the active app (Claude Manager is, when the person just clicked in it),
    /// then has it bring its windows up.
    async fn bring_forward(
        &self,
        app: &AppHandle,
        key: AppKey,
        connection: &Connection,
        message: FromMain,
    ) -> Result<(), ApiError> {
        if message == FromMain::Raise {
            self.raised(key);
        }
        if let Some(process) = connection.process {
            let _ = app.run_on_main_thread(move || {
                if !appkit::activate_process(process) {
                    tracing::debug!("macOS did not let the desktop helper come forward");
                }
            });
        }
        connection
            .commands
            .send(message)
            .await
            .map_err(|_| ApiError::disconnected())
    }

    fn raised(&self, key: AppKey) {
        if let Some(entry) = self.lock().get_mut(&key) {
            entry.raised_at = Some(tokio::time::Instant::now());
        }
    }

    /// Has the account's helper end its desktop app as quitting it from a window does, and
    /// answers once the helper is gone; one still starting is asked as soon as it answers.
    /// Only a helper that said its session ended counts: one that just went away may still
    /// show its windows.
    pub(crate) async fn close(&self, key: AppKey) -> Result<(), ApiError> {
        // The person closes it: nothing brings it back.
        if let Some(entry) = self.lock().get_mut(&key) {
            entry.raised_at = None;
        }
        let over = async {
            loop {
                let changed = self.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                match self.closing(key) {
                    Closing::Over => return Ok(()),
                    Closing::Connected(connection) => {
                        return close_through(connection)
                            .await
                            .map_err(|error| status::about(key.app, error));
                    }
                    Closing::Starting => changed.await,
                }
            }
        };
        tokio::time::timeout(CLOSE_LIMIT + HELPER_EXIT_WAIT, over)
            .await
            .unwrap_or_else(|_| Err(status::about(key.app, still_closing())))
    }

    fn closing(&self, key: AppKey) -> Closing {
        match self.lock().get(&key) {
            None => Closing::Over,
            Some(Entry {
                connection: Some(connection),
                ..
            }) => Closing::Connected(connection.clone()),
            Some(entry) if entry.is_starting => Closing::Starting,
            Some(_) => Closing::Over,
        }
    }

    /// Finds the helpers that run already, from before this launch of Claude Manager.
    pub(crate) fn discover(app: &AppHandle) {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            let helpers = app.state::<DesktopHelpers>();
            let has_bundle = helpers.claude.is_some() || helpers.chrome.is_some();
            let Some(run_dir) = helpers.run_dir.clone().filter(|_| has_bundle) else {
                return;
            };
            for socket in sockets_in(&run_dir) {
                if let Err(error) = helpers.connect(&app, &socket, None).await {
                    tracing::debug!(code = %error.code, "a desktop helper's socket did not answer");
                }
            }
        });
    }

    async fn connect_while_starting(
        &self,
        app: &AppHandle,
        socket: &Path,
        key: AppKey,
    ) -> Result<Connection, ApiError> {
        let deadline = tokio::time::Instant::now() + START_WAIT;
        loop {
            match self.connect(app, socket, Some(key)).await {
                Ok(connection) => return Ok(connection),
                Err(error) if tokio::time::Instant::now() >= deadline => return Err(error),
                Err(_) => tokio::time::sleep(RETRY_DELAY).await,
            }
        }
    }

    /// Connects to a helper and keeps hearing it; `expected` is the account and app it must
    /// run.
    async fn connect(
        &self,
        app: &AppHandle,
        socket: &Path,
        expected: Option<AppKey>,
    ) -> Result<Connection, ApiError> {
        let unreachable = |_| {
            ApiError::new(
                ErrorCode::Disconnected,
                "the desktop helper does not answer",
            )
        };
        let stream = UnixStream::connect(socket).await.map_err(unreachable)?;
        let peer = stream.peer_cred().map_err(unreachable)?;
        if peer.uid() != nix::unistd::Uid::effective().as_raw() {
            return Err(ApiError::internal(
                "the desktop helper's socket is another user's",
            ));
        }
        let (reader, writer) = stream.into_split();
        let mut lines = Lines::new(reader);
        let hello = tokio::time::timeout(HELLO_WAIT, lines.next::<FromHelper>()).await;
        let key = match hello {
            Ok(Ok(Some(FromHelper::Hello { instance, app }))) => {
                let instance = instance
                    .parse()
                    .map_err(|_| ApiError::internal("the desktop helper named no account"))?;
                AppKey::new(instance, app)
            }
            _ => return Err(ApiError::internal("the desktop helper did not say hello")),
        };
        if expected.is_some_and(|expected| expected != key) {
            return Err(ApiError::internal(
                "the socket belongs to another account's helper",
            ));
        }
        let (commands, outgoing) = mpsc::channel(8);
        let (farewell, ended) = watch::channel(None);
        let connection = Connection {
            process: peer.pid(),
            commands,
            ended,
        };
        {
            let mut inner = self.lock();
            let entry = inner.entry(key).or_insert_with(|| Entry {
                status: DesktopStatus::starting(key, None),
                connection: None,
                is_starting: false,
                raised_at: None,
            });
            entry.connection = Some(connection.clone());
            entry.is_starting = false;
        }
        self.changed.notify_waiters();
        tauri::async_runtime::spawn(write_to(writer, outgoing));
        tauri::async_runtime::spawn(listen(
            app.clone(),
            key,
            lines,
            connection.process,
            farewell,
        ));
        Ok(connection)
    }

    /// The helper that runs, if any. One whose session is over quits any moment, unless its app
    /// is opened again there: that is waited for, so that nothing is asked of it in vain.
    async fn running(&self, key: AppKey) -> Option<Connection> {
        let settled = async {
            loop {
                let changed = self.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if !self.is_leaving(key) {
                    return;
                }
                changed.await;
            }
        };
        let _ = tokio::time::timeout(HELPER_EXIT_WAIT, settled).await;
        self.connection(key)
    }

    fn is_leaving(&self, key: AppKey) -> bool {
        self.lock().get(&key).is_some_and(|entry| {
            entry.connection.is_some()
                && matches!(entry.status.phase, Phase::Closed | Phase::Failed)
        })
    }

    fn connection(&self, key: AppKey) -> Option<Connection> {
        self.lock()
            .get(&key)
            .and_then(|entry| entry.connection.clone())
    }

    /// False when the helper is starting already.
    fn mark_starting(&self, key: AppKey) -> bool {
        let mut inner = self.lock();
        if inner.get(&key).is_some_and(|entry| entry.is_starting) {
            return false;
        }
        inner.insert(
            key,
            Entry {
                status: DesktopStatus::starting(key, None),
                connection: None,
                is_starting: true,
                raised_at: None,
            },
        );
        true
    }

    fn report(&self, app: &AppHandle, status: DesktopStatus) {
        let Some(key) = status.key() else {
            return;
        };
        if let Some(entry) = self.lock().get_mut(&key) {
            entry.status = status.clone();
        }
        self.changed.notify_waiters();
        emit_to_main(app, &status);
    }

    fn fail(&self, app: &AppHandle, key: AppKey, error: ApiError) {
        let status = DesktopStatus::failed(key, error);
        if let Some(entry) = self.lock().get_mut(&key) {
            entry.status = status.clone();
            entry.connection = None;
            entry.is_starting = false;
        }
        self.changed.notify_waiters();
        emit_to_main(app, &status);
    }

    /// The helper's socket closed.
    fn gone(&self, app: &AppHandle, key: AppKey) {
        let (closed, was_raised) = self.forget(key);
        self.changed.notify_waiters();
        if let Some(closed) = closed {
            emit_to_main(app, &closed);
        }
        if was_raised {
            crate::desktop::wanted::check_again(app, key);
        }
    }

    /// The session is over, unless it failed (kept for its status until the app opens again):
    /// the status to tell, and whether the helper was raised just before.
    fn forget(&self, key: AppKey) -> (Option<DesktopStatus>, bool) {
        let mut inner = self.lock();
        match inner.get_mut(&key) {
            Some(entry) if entry.status.phase == Phase::Failed => {
                entry.connection = None;
                (None, false)
            }
            Some(entry) if entry.is_starting => (None, false),
            Some(entry) => {
                let was_raised = entry
                    .raised_at
                    .is_some_and(|at| at.elapsed() < RAISED_LATELY);
                inner.remove(&key);
                (Some(DesktopStatus::new(key, Phase::Closed)), was_raised)
            }
            None => (None, false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<AppKey, Entry>> {
        // Entries are replaced whole.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Sends the helper `close` and waits for its socket to end, after it said how its session
/// ended.
async fn close_through(connection: Connection) -> Result<(), ApiError> {
    let Connection {
        commands,
        mut ended,
        ..
    } = connection;
    // A helper whose socket just closed has its answer below all the same.
    let _ = commands.send(FromMain::Close).await;
    let said_goodbye = match ended.wait_for(Option::is_some).await {
        Ok(farewell) => *farewell == Some(true),
        // The connection's reader is gone without a word.
        Err(_) => false,
    };
    if said_goodbye {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Disconnected,
            "the desktop helper went away without closing Claude Desktop",
        )
        .with_param("reason", HELPER_LEFT))
    }
}

async fn write_to(mut writer: OwnedWriteHalf, mut outgoing: mpsc::Receiver<FromMain>) {
    while let Some(message) = outgoing.recv().await {
        if protocol::write(&mut writer, &message).await.is_err() {
            return;
        }
    }
}

async fn listen(
    app: AppHandle,
    key: AppKey,
    lines: Lines<OwnedReadHalf>,
    process: Option<i32>,
    farewell: watch::Sender<Option<bool>>,
) {
    let helpers = app.state::<DesktopHelpers>();
    let activate = || {
        if let Some(process) = process {
            let _ = app.run_on_main_thread(move || {
                // Only while the person is in Claude Manager.
                if appkit::is_active() {
                    appkit::activate_process(process);
                }
            });
        }
    };
    let said_goodbye = hear(key, lines, |status| helpers.report(&app, status), activate).await;
    farewell.send_replace(Some(said_goodbye));
    helpers.gone(&app, key);
}

/// Hears a helper until its socket ends; true when it said how its session ended first.
async fn hear<R: AsyncRead + Unpin>(
    key: AppKey,
    mut lines: Lines<R>,
    mut report: impl FnMut(DesktopStatus),
    mut activate: impl FnMut(),
) -> bool {
    let mut said_goodbye = false;
    loop {
        match lines.next::<FromHelper>().await {
            Ok(Some(FromHelper::Status { status })) if status.key() == Some(key) => {
                said_goodbye = matches!(status.phase, Phase::Closed | Phase::Failed);
                report(status);
            }
            Ok(Some(FromHelper::Activate)) => activate(),
            Ok(Some(_)) => {
                tracing::info!("a desktop helper broke its protocol; dropping it");
                return false;
            }
            Ok(None) => return said_goodbye,
            Err(error) => {
                tracing::info!(%error, "lost a desktop helper");
                return false;
            }
        }
    }
}

/// The helpers' sockets in `run/`.
fn sockets_in(run_dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(run_dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_str().is_some_and(is_socket_name))
        .map(|entry| entry.path())
        .collect()
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;
    use cm_proto::ErrorCode;

    use super::*;

    fn no_helpers() -> DesktopHelpers {
        DesktopHelpers {
            claude: None,
            chrome: None,
            run_dir: None,
            inner: Mutex::default(),
            changed: Notify::new(),
        }
    }

    fn helpers_with(key: AppKey, connection: Connection) -> DesktopHelpers {
        let helpers = no_helpers();
        add(&helpers, key, connection);
        helpers
    }

    fn add(helpers: &DesktopHelpers, key: AppKey, connection: Connection) {
        helpers.lock().insert(
            key,
            Entry {
                status: DesktopStatus::new(key, Phase::Running),
                connection: Some(connection),
                is_starting: false,
                raised_at: None,
            },
        );
    }

    /// A connection whose helper the test plays: it hears what Claude Manager sends, and says
    /// how the socket ended.
    fn connection() -> (
        Connection,
        mpsc::Receiver<FromMain>,
        watch::Sender<Option<bool>>,
    ) {
        let (commands, heard) = mpsc::channel(8);
        let (farewell, ended) = watch::channel(None);
        let connection = Connection {
            process: None,
            commands,
            ended,
        };
        (connection, heard, farewell)
    }

    /// The helper's side of a socket: the given lines, then the end.
    async fn helper_says(key: AppKey, statuses: &[Phase]) -> bool {
        let (mut near, far) = tokio::io::duplex(4096);
        for phase in statuses {
            let status = DesktopStatus::new(key, *phase);
            protocol::write(&mut near, &FromHelper::Status { status })
                .await
                .unwrap();
        }
        drop(near);
        let mut reported = Vec::new();
        let said_goodbye = hear(key, Lines::new(far), |status| reported.push(status), || {}).await;
        assert_eq!(reported.len(), statuses.len());
        said_goodbye
    }

    #[tokio::test]
    async fn a_helper_said_goodbye_only_with_a_final_status_before_its_socket_ended() {
        let key = AppKey::claude(InstanceId::generate());
        assert!(helper_says(key, &[Phase::Running, Phase::Closed]).await);
        assert!(helper_says(key, &[Phase::Failed]).await);
        // One from before `close` drops the connection and keeps its windows.
        assert!(!helper_says(key, &[Phase::Running]).await);
        assert!(!helper_says(key, &[]).await);
    }

    #[tokio::test]
    async fn closing_answers_once_the_helper_said_its_session_ended_and_left() {
        let key = AppKey::claude(InstanceId::generate());
        let (connection, mut heard, farewell) = connection();
        let helpers = helpers_with(key, connection);
        let helper = tokio::spawn(async move {
            assert_eq!(heard.recv().await, Some(FromMain::Close));
            farewell.send_replace(Some(true));
        });
        helpers.close(key).await.unwrap();
        helper.await.unwrap();
    }

    #[tokio::test]
    async fn a_helper_that_left_without_saying_so_did_not_close() {
        let key = AppKey::claude(InstanceId::generate());
        let (connection, mut heard, farewell) = connection();
        let helpers = helpers_with(key, connection);
        tokio::spawn(async move {
            assert_eq!(heard.recv().await, Some(FromMain::Close));
            farewell.send_replace(Some(false));
        });
        let error = helpers.close(key).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Disconnected);
        assert_eq!(error.param("reason"), Some(HELPER_LEFT));
    }

    #[tokio::test(start_paused = true)]
    async fn a_helper_that_never_ends_is_still_closing() {
        let key = AppKey::claude(InstanceId::generate());
        let (connection, _heard, _farewell) = connection();
        let helpers = helpers_with(key, connection);
        let error = helpers.close(key).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Busy);
    }

    #[tokio::test]
    async fn nothing_to_close_without_a_helper() {
        let key = AppKey::claude(InstanceId::generate());
        no_helpers().close(key).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn opening_waits_for_a_helper_whose_session_is_over() {
        fn says(helpers: &DesktopHelpers, key: AppKey, phase: Phase) {
            if let Some(entry) = helpers.lock().get_mut(&key) {
                entry.status = DesktopStatus::new(key, phase);
            }
            helpers.changed.notify_waiters();
        }
        let key = AppKey::claude(InstanceId::generate());
        for goes in [true, false] {
            let (connection, _heard, _farewell) = connection();
            let helpers = std::sync::Arc::new(helpers_with(key, connection));
            assert!(helpers.running(key).await.is_some());
            says(&helpers, key, Phase::Closed);
            let helper = std::sync::Arc::clone(&helpers);
            let later = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if goes {
                    helper.forget(key);
                    helper.changed.notify_waiters();
                } else {
                    // Its Dock icon was clicked.
                    says(&helper, key, Phase::Starting);
                }
            });
            let asked = tokio::time::Instant::now();
            assert_eq!(helpers.running(key).await.is_none(), goes);
            assert!(asked.elapsed() >= Duration::from_millis(200));
            later.await.unwrap();
        }
    }

    #[tokio::test]
    async fn the_two_apps_of_one_account_are_helpers_of_their_own() {
        let instance = InstanceId::generate();
        let claude = AppKey::claude(instance);
        let chrome = AppKey::new(instance, DesktopApp::Chrome);
        let (claude_connection, mut claude_heard, _claude_farewell) = connection();
        let (chrome_connection, mut chrome_heard, farewell) = connection();
        let helpers = helpers_with(claude, claude_connection);
        add(&helpers, chrome, chrome_connection);
        assert_eq!(helpers.statuses().len(), 2);
        let helper = tokio::spawn(async move {
            assert_eq!(chrome_heard.recv().await, Some(FromMain::Close));
            farewell.send_replace(Some(true));
        });
        helpers.close(chrome).await.unwrap();
        helper.await.unwrap();
        assert!(claude_heard.try_recv().is_err(), "Claude Desktop stays");
        assert!(!helpers.forget(chrome).1);
        assert_eq!(
            helpers.statuses(),
            [DesktopStatus::new(claude, Phase::Running)]
        );
    }

    #[test]
    fn forgets_a_refusal_once_the_person_answered_it() {
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        let helpers = no_helpers();
        let refused = |error: ApiError| Entry {
            status: DesktopStatus::failed(key, error),
            connection: None,
            is_starting: false,
            raised_at: None,
        };
        let refusal = ApiError::new(ErrorCode::Busy, "Google Chrome is already open")
            .with_param("account", "w1")
            .with_param("reason", "open_elsewhere");
        helpers
            .lock()
            .insert(key, refused(ApiError::disconnected()));
        assert!(!helpers.forget_refusal(key), "another failure stays");
        helpers.lock().insert(key, refused(refusal));
        assert!(helpers.forget_refusal(key));
        assert!(helpers.statuses().is_empty());
        assert!(!helpers.forget_refusal(key), "once");

        let (connection, _heard, _farewell) = connection();
        add(&helpers, key, connection);
        assert!(!helpers.forget_refusal(key), "one that runs stays");
    }

    #[tokio::test(start_paused = true)]
    async fn a_helper_that_leaves_right_after_it_was_raised_is_checked_again() {
        let key = AppKey::new(InstanceId::generate(), DesktopApp::Chrome);
        for (wait, expected) in [(Duration::ZERO, true), (RAISED_LATELY, false)] {
            let (connection, _heard, _farewell) = connection();
            let helpers = helpers_with(key, connection);
            helpers.raised(key);
            tokio::time::advance(wait).await;
            let (closed, was_raised) = helpers.forget(key);
            assert_eq!(closed, Some(DesktopStatus::new(key, Phase::Closed)));
            assert_eq!(was_raised, expected);
        }
    }
}
