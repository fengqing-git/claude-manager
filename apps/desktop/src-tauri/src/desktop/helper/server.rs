//! Inside the helper: its socket, where Claude Manager hears the session's status and asks to
//! bring the windows forward or to close them, and the rules that depend on Claude Manager
//! being in front.

use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, mpsc, watch};

use super::appkit;
use super::protocol::{self, FromHelper, FromMain, Lines};
use crate::desktop::DesktopSessions;
use crate::desktop::status::{AppKey, DesktopStatus, Phase};
use crate::link::DaemonLink;

/// Connections at once: Claude Manager, and perhaps a second copy of it that is just starting.
const MAX_CLIENTS: usize = 4;
/// How long the helper waits, once the session is over, for Claude Manager to hear how.
const FINAL_STATUS_WAIT: Duration = Duration::from_secs(5);

pub(crate) struct HelperHost {
    key: AppKey,
    statuses: watch::Sender<Option<DesktopStatus>>,
    clients: Mutex<Vec<Client>>,
    /// A client was told the session's final status.
    told_final: Notify,
    /// A close is under way; more `close` lines wait for the same one.
    is_closing: AtomicBool,
}

struct Client {
    number: u64,
    process: Option<i32>,
    activations: mpsc::Sender<()>,
}

impl HelperHost {
    pub(super) fn new(key: AppKey) -> Self {
        Self {
            key,
            statuses: watch::Sender::new(None),
            clients: Mutex::new(Vec::new()),
            told_final: Notify::new(),
            is_closing: AtomicBool::new(false),
        }
    }

    pub(super) fn key(&self) -> AppKey {
        self.key
    }

    /// Where the session's statuses go.
    pub(super) fn statuses(&self) -> watch::Sender<Option<DesktopStatus>> {
        self.statuses.clone()
    }

    /// Claude Manager is the app in front: the person waits there for the desktop app.
    pub(crate) fn is_main_in_front(&self) -> bool {
        let Some(front) = appkit::frontmost_process() else {
            return false;
        };
        self.lock()
            .iter()
            .any(|client| client.process == Some(front))
    }

    /// A window is about to take the focus. Claude Manager, while in front, makes the helper
    /// active; otherwise the helper asks macOS itself, which only lets it if nobody else is
    /// in the way.
    pub(crate) fn want_focus(&self, app: &AppHandle) {
        if appkit::is_active() {
            return;
        }
        if self.is_main_in_front() {
            for client in self.lock().iter() {
                let _ = client.activations.try_send(());
            }
        } else {
            let _ = app.run_on_main_thread(appkit::activate_self);
        }
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Client>> {
        // Clients are added and removed whole.
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The helper's socket, with its lock held for the helper's whole run.
pub(super) struct Listening {
    /// Made before the runtime runs; served from it.
    listener: std::os::unix::net::UnixListener,
    path: PathBuf,
    _lock: std::fs::File,
}

impl Drop for Listening {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum ListenError {
    /// Another helper runs this account's app.
    #[error("another helper runs this account's desktop app")]
    Taken,
    #[error("the socket path does not fit")]
    PathTooLong,
    #[error("could not listen on the helper's socket")]
    Io(#[from] io::Error),
}

/// Takes the lock of the account's app, then its socket (a stale one from a helper that crashed goes).
pub(super) fn listen(run_dir: &Path, key: AppKey) -> Result<Listening, ListenError> {
    let path = super::socket_path(run_dir, key).ok_or(ListenError::PathTooLong)?;
    // The daemon makes it; a helper may start first.
    cm_platform::create_private_dir(run_dir).map_err(io::Error::other)?;
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(super::lock_path(run_dir, key))?;
    if lock.try_lock().is_err() {
        return Err(ListenError::Taken);
    }
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    let listener = std::os::unix::net::UnixListener::bind(&path)?;
    listener.set_nonblocking(true)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(Listening {
        listener,
        path,
        _lock: lock,
    })
}

/// Serves Claude Manager until the helper ends; ends the helper once its session is over and
/// Claude Manager heard the final status (or nobody came to hear it).
pub(super) async fn serve(app: AppHandle, listening: Listening, host: Arc<HelperHost>) {
    tauri::async_runtime::spawn(end_with_the_session(app.clone(), Arc::clone(&host)));
    let listener = match listening
        .listener
        .try_clone()
        .and_then(UnixListener::from_std)
    {
        Ok(listener) => listener,
        Err(error) => {
            tracing::warn!(%error, "could not serve the helper's socket");
            return;
        }
    };
    let mut next = 1;
    loop {
        let stream = match listener.accept().await {
            Ok((stream, _)) => stream,
            Err(error) => {
                tracing::warn!(%error, "the helper's socket failed");
                return;
            }
        };
        if !is_same_user(&stream) || host.lock().len() >= MAX_CLIENTS {
            continue;
        }
        let number = next;
        next += 1;
        tauri::async_runtime::spawn(talk(app.clone(), Arc::clone(&host), stream, number));
    }
}

fn is_same_user(stream: &UnixStream) -> bool {
    stream
        .peer_cred()
        .is_ok_and(|peer| peer.uid() == nix::unistd::Uid::effective().as_raw())
}

async fn talk(app: AppHandle, host: Arc<HelperHost>, stream: UnixStream, number: u64) {
    let process = stream.peer_cred().ok().and_then(|peer| peer.pid());
    let (activations, mut activation_requests) = mpsc::channel(4);
    host.lock().push(Client {
        number,
        process,
        activations,
    });
    let (reader, mut writer) = stream.into_split();
    let mut lines = Lines::new(reader);
    let mut statuses = host.statuses.subscribe();
    let hello = FromHelper::Hello {
        instance: host.key.instance.to_string(),
        app: host.key.app,
    };
    let mut is_open = protocol::write(&mut writer, &hello).await.is_ok();
    // The latest status first, then each change.
    statuses.mark_changed();
    while is_open {
        tokio::select! {
            changed = statuses.changed() => {
                let Ok(()) = changed else { break };
                let status = statuses.borrow_and_update().clone();
                let Some(status) = status else { continue };
                let is_final = matches!(status.phase, Phase::Closed | Phase::Failed);
                is_open = protocol::write(&mut writer, &FromHelper::Status { status }).await.is_ok();
                if is_open && is_final {
                    host.told_final.notify_waiters();
                }
            }
            Some(()) = activation_requests.recv() => {
                is_open = protocol::write(&mut writer, &FromHelper::Activate).await.is_ok();
            }
            message = lines.next::<FromMain>() => match message {
                Ok(Some(FromMain::Open)) => open_again(&app, host.key).await,
                Ok(Some(FromMain::Raise)) => raise(&app, host.key).await,
                // On its own task: this connection goes on to tell Claude Manager the final
                // status, after which the helper quits.
                Ok(Some(FromMain::Close)) => {
                    if !host.is_closing.swap(true, Ordering::AcqRel) {
                        tauri::async_runtime::spawn(close(app.clone(), Arc::clone(&host)));
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    tracing::info!(%error, "dropped a connection to the helper");
                    break;
                }
            },
        }
    }
    host.lock().retain(|client| client.number != number);
}

/// The daemon wants the app seen.
async fn raise(app: &AppHandle, key: AppKey) {
    if let Some(sessions) = app.try_state::<DesktopSessions>() {
        sessions.raise(key).await;
    }
}

/// The person opened the desktop app again from Claude Manager.
async fn open_again(app: &AppHandle, key: AppKey) {
    let (Some(sessions), Some(link)) = (
        app.try_state::<DesktopSessions>(),
        app.try_state::<DaemonLink>(),
    ) else {
        return;
    };
    if let Err(error) = sessions.open(app, &link, key).await {
        tracing::info!(code = %error.code, "could not bring the desktop app forward");
    }
}

/// The person closed the desktop app from Claude Manager.
async fn close(app: AppHandle, host: Arc<HelperHost>) {
    if let Some(sessions) = app.try_state::<DesktopSessions>()
        && let Err(error) = sessions.close(host.key).await
    {
        tracing::info!(code = %error.code, "the desktop app did not close in time");
    }
    // One that failed may be asked again.
    host.is_closing.store(false, Ordering::Release);
}

async fn end_with_the_session(app: AppHandle, host: Arc<HelperHost>) {
    let mut statuses = host.statuses.subscribe();
    loop {
        let is_over = statuses
            .borrow_and_update()
            .as_ref()
            .is_some_and(|status| matches!(status.phase, Phase::Closed | Phase::Failed));
        if is_over {
            // Clients connected now were told already; one that connects later is told on
            // arrival.
            let told = host.told_final.notified();
            if host.lock().is_empty() {
                let _ = tokio::time::timeout(FINAL_STATUS_WAIT, told).await;
            } else {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            // Not when the person opened the app again meanwhile, from its Dock icon or from
            // Claude Manager.
            let is_done = app
                .try_state::<DesktopSessions>()
                .is_none_or(|sessions| sessions.retire(host.key));
            if is_done {
                break;
            }
        }
        if statuses.changed().await.is_err() {
            return;
        }
    }
    tracing::info!("the desktop session is over; the helper quits");
    app.exit(0);
}
