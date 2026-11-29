//! In Claude Manager: the accounts whose desktop app runs in a helper. Opening one starts its
//! helper, or brings the running one forward; closing one has the helper end its session and
//! quit. The helper's statuses reach the main window as `desktop-status`, like those of a
//! session in this process. A helper outlives Claude Manager, so at launch Claude Manager finds
//! the ones already running in `run/`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::{InstanceId, Language};
use cm_proto::{ApiError, ErrorCode};
use tauri::{AppHandle, Manager};
use tokio::io::AsyncRead;
use tokio::net::UnixStream;
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::{Notify, mpsc, watch};

use super::protocol::{self, FromHelper, FromMain, Lines};
use super::{appkit, is_socket_name, launch, socket_path};
use crate::desktop::sessions::{CLOSE_LIMIT, emit_to_main, still_closing};
use crate::desktop::status::{DesktopStatus, Phase};

/// How long a starting helper may take to answer on its socket.
const START_WAIT: Duration = Duration::from_secs(15);
const RETRY_DELAY: Duration = Duration::from_millis(100);
/// How long a helper may take to say hello.
const HELLO_WAIT: Duration = Duration::from_secs(3);
/// How long a helper may take to quit once it told Claude Manager how its session ended: it
/// quits 200 ms after that while Claude Manager is connected (`server::end_with_the_session`).
const HELPER_EXIT_WAIT: Duration = Duration::from_secs(5);
/// `reason` of the error when a helper went away without saying its session ended, as one
/// from before `close` drops the connection it can't read and keeps its windows.
const HELPER_LEFT: &str = "desktop_helper_left";

pub(crate) struct DesktopHelpers {
    bundle: Option<PathBuf>,
    run_dir: Option<PathBuf>,
    inner: Mutex<HashMap<InstanceId, Entry>>,
    /// Some entry changed: a helper connected, reported, failed or went away.
    changed: Notify,
}

struct Entry {
    status: DesktopStatus,
    /// `None` while the helper starts, and for one that failed (kept for its status).
    connection: Option<Connection>,
    is_starting: bool,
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
        let bundle = launch::helper_bundle();
        if bundle.is_none() {
            tracing::info!("no desktop helper; the desktop app runs in this process");
        }
        Self {
            bundle,
            run_dir,
            inner: Mutex::default(),
            changed: Notify::new(),
        }
    }

    /// Whether desktop apps run in helpers here.
    pub(crate) fn is_available(&self) -> bool {
        self.bundle.is_some() && self.run_dir.is_some()
    }

    pub(crate) fn statuses(&self) -> Vec<DesktopStatus> {
        self.lock()
            .values()
            .map(|entry| entry.status.clone())
            .collect()
    }

    /// Opens the account's desktop app in its helper, or brings the running one forward.
    pub(crate) async fn open(
        &self,
        app: &AppHandle,
        instance: InstanceId,
        language: Language,
    ) -> Result<(), ApiError> {
        let (Some(bundle), Some(run_dir)) = (self.bundle.clone(), self.run_dir.clone()) else {
            return Err(ApiError::internal("there is no desktop helper"));
        };
        let socket = socket_path(&run_dir, instance)
            .ok_or_else(|| ApiError::internal("the desktop helper's socket path is too long"))?;
        if let Some(connection) = self.connection(instance) {
            return bring_forward(app, &connection).await;
        }
        if !self.mark_starting(instance) {
            return Ok(());
        }
        // A helper from before Claude Manager started, not found yet.
        if let Ok(connection) = self.connect(app, &socket, Some(instance)).await {
            return bring_forward(app, &connection).await;
        }
        self.report(app, DesktopStatus::starting(instance, None));
        let started = async {
            launch::launch(&bundle, instance, language)?;
            self.connect_while_starting(app, &socket, instance).await
        };
        match started.await {
            Ok(_) => Ok(()),
            Err(error) => {
                self.fail(app, instance, error.clone());
                Err(error)
            }
        }
    }

    /// Has the account's helper end its desktop app as quitting it from a window does, and
    /// answers once the helper is gone; one still starting is asked as soon as it answers.
    /// Only a helper that said its session ended counts: one that just went away may still
    /// show its windows.
    pub(crate) async fn close(&self, instance: InstanceId) -> Result<(), ApiError> {
        let over = async {
            loop {
                let changed = self.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                match self.closing(instance) {
                    Closing::Over => return Ok(()),
                    Closing::Connected(connection) => return close_through(connection).await,
                    Closing::Starting => changed.await,
                }
            }
        };
        tokio::time::timeout(CLOSE_LIMIT + HELPER_EXIT_WAIT, over)
            .await
            .unwrap_or_else(|_| Err(still_closing()))
    }

    fn closing(&self, instance: InstanceId) -> Closing {
        match self.lock().get(&instance) {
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
            let Some(run_dir) = helpers.run_dir.clone().filter(|_| helpers.is_available()) else {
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
        instance: InstanceId,
    ) -> Result<Connection, ApiError> {
        let deadline = tokio::time::Instant::now() + START_WAIT;
        loop {
            match self.connect(app, socket, Some(instance)).await {
                Ok(connection) => return Ok(connection),
                Err(error) if tokio::time::Instant::now() >= deadline => return Err(error),
                Err(_) => tokio::time::sleep(RETRY_DELAY).await,
            }
        }
    }

    /// Connects to a helper and keeps hearing it; `expected` is the account it must run.
    async fn connect(
        &self,
        app: &AppHandle,
        socket: &Path,
        expected: Option<InstanceId>,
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
        let instance = match hello {
            Ok(Ok(Some(FromHelper::Hello { instance }))) => instance
                .parse::<InstanceId>()
                .map_err(|_| ApiError::internal("the desktop helper named no account"))?,
            _ => return Err(ApiError::internal("the desktop helper did not say hello")),
        };
        if expected.is_some_and(|expected| expected != instance) {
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
            let entry = inner.entry(instance).or_insert_with(|| Entry {
                status: DesktopStatus::starting(instance, None),
                connection: None,
                is_starting: false,
            });
            entry.connection = Some(connection.clone());
            entry.is_starting = false;
        }
        self.changed.notify_waiters();
        tauri::async_runtime::spawn(write_to(writer, outgoing));
        tauri::async_runtime::spawn(listen(
            app.clone(),
            instance,
            lines,
            connection.process,
            farewell,
        ));
        Ok(connection)
    }

    fn connection(&self, instance: InstanceId) -> Option<Connection> {
        self.lock()
            .get(&instance)
            .and_then(|entry| entry.connection.clone())
    }

    /// False when the account's helper is starting already.
    fn mark_starting(&self, instance: InstanceId) -> bool {
        let mut inner = self.lock();
        if inner.get(&instance).is_some_and(|entry| entry.is_starting) {
            return false;
        }
        inner.insert(
            instance,
            Entry {
                status: DesktopStatus::starting(instance, None),
                connection: None,
                is_starting: true,
            },
        );
        true
    }

    fn report(&self, app: &AppHandle, status: DesktopStatus) {
        let Ok(instance) = status.instance.parse::<InstanceId>() else {
            return;
        };
        if let Some(entry) = self.lock().get_mut(&instance) {
            entry.status = status.clone();
        }
        self.changed.notify_waiters();
        emit_to_main(app, &status);
    }

    fn fail(&self, app: &AppHandle, instance: InstanceId, error: ApiError) {
        let status = DesktopStatus::failed(instance, error);
        if let Some(entry) = self.lock().get_mut(&instance) {
            entry.status = status.clone();
            entry.connection = None;
            entry.is_starting = false;
        }
        self.changed.notify_waiters();
        emit_to_main(app, &status);
    }

    /// The helper's socket closed: the session is over, unless it failed (kept for its
    /// status until the account opens again).
    fn gone(&self, app: &AppHandle, instance: InstanceId) {
        let closed = {
            let mut inner = self.lock();
            match inner.get_mut(&instance) {
                Some(entry) if entry.status.phase == Phase::Failed => {
                    entry.connection = None;
                    None
                }
                Some(entry) if entry.is_starting => None,
                Some(_) => {
                    inner.remove(&instance);
                    Some(DesktopStatus::new(instance, Phase::Closed))
                }
                None => None,
            }
        };
        self.changed.notify_waiters();
        if let Some(closed) = closed {
            emit_to_main(app, &closed);
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Entry>> {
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

/// Makes the helper the active app (Claude Manager is, since the person just clicked in it),
/// then has it bring its windows up.
async fn bring_forward(app: &AppHandle, connection: &Connection) -> Result<(), ApiError> {
    if let Some(process) = connection.process {
        let _ = app.run_on_main_thread(move || {
            if !appkit::activate_process(process) {
                tracing::debug!("macOS did not let the desktop helper come forward");
            }
        });
    }
    connection
        .commands
        .send(FromMain::Open)
        .await
        .map_err(|_| ApiError::disconnected())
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
    instance: InstanceId,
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
    let said_goodbye = hear(
        instance,
        lines,
        |status| helpers.report(&app, status),
        activate,
    )
    .await;
    farewell.send_replace(Some(said_goodbye));
    helpers.gone(&app, instance);
}

/// Hears a helper until its socket ends; true when it said how its session ended first.
async fn hear<R: AsyncRead + Unpin>(
    instance: InstanceId,
    mut lines: Lines<R>,
    mut report: impl FnMut(DesktopStatus),
    mut activate: impl FnMut(),
) -> bool {
    let mut said_goodbye = false;
    loop {
        match lines.next::<FromHelper>().await {
            Ok(Some(FromHelper::Status { status })) if status.instance == instance.to_string() => {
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
    use cm_proto::ErrorCode;

    use super::*;

    fn helpers_with(instance: InstanceId, connection: Connection) -> DesktopHelpers {
        let helpers = DesktopHelpers {
            bundle: None,
            run_dir: None,
            inner: Mutex::default(),
            changed: Notify::new(),
        };
        helpers.lock().insert(
            instance,
            Entry {
                status: DesktopStatus::new(instance, Phase::Running),
                connection: Some(connection),
                is_starting: false,
            },
        );
        helpers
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
    async fn helper_says(instance: InstanceId, statuses: &[Phase]) -> bool {
        let (mut near, far) = tokio::io::duplex(4096);
        for phase in statuses {
            let status = DesktopStatus::new(instance, *phase);
            protocol::write(&mut near, &FromHelper::Status { status })
                .await
                .unwrap();
        }
        drop(near);
        let mut reported = Vec::new();
        let said_goodbye = hear(
            instance,
            Lines::new(far),
            |status| reported.push(status),
            || {},
        )
        .await;
        assert_eq!(reported.len(), statuses.len());
        said_goodbye
    }

    #[tokio::test]
    async fn a_helper_said_goodbye_only_with_a_final_status_before_its_socket_ended() {
        let instance = InstanceId::generate();
        assert!(helper_says(instance, &[Phase::Running, Phase::Closed]).await);
        assert!(helper_says(instance, &[Phase::Failed]).await);
        // One from before `close` drops the connection and keeps its windows.
        assert!(!helper_says(instance, &[Phase::Running]).await);
        assert!(!helper_says(instance, &[]).await);
    }

    #[tokio::test]
    async fn closing_answers_once_the_helper_said_its_session_ended_and_left() {
        let instance = InstanceId::generate();
        let (connection, mut heard, farewell) = connection();
        let helpers = helpers_with(instance, connection);
        let helper = tokio::spawn(async move {
            assert_eq!(heard.recv().await, Some(FromMain::Close));
            farewell.send_replace(Some(true));
        });
        helpers.close(instance).await.unwrap();
        helper.await.unwrap();
    }

    #[tokio::test]
    async fn a_helper_that_left_without_saying_so_did_not_close() {
        let instance = InstanceId::generate();
        let (connection, mut heard, farewell) = connection();
        let helpers = helpers_with(instance, connection);
        tokio::spawn(async move {
            assert_eq!(heard.recv().await, Some(FromMain::Close));
            farewell.send_replace(Some(false));
        });
        let error = helpers.close(instance).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Disconnected);
        assert_eq!(error.param("reason"), Some(HELPER_LEFT));
    }

    #[tokio::test(start_paused = true)]
    async fn a_helper_that_never_ends_is_still_closing() {
        let instance = InstanceId::generate();
        let (connection, _heard, _farewell) = connection();
        let helpers = helpers_with(instance, connection);
        let error = helpers.close(instance).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Busy);
    }

    #[tokio::test]
    async fn nothing_to_close_without_a_helper() {
        let helpers = DesktopHelpers {
            bundle: None,
            run_dir: None,
            inner: Mutex::default(),
            changed: Notify::new(),
        };
        helpers.close(InstanceId::generate()).await.unwrap();
    }
}
