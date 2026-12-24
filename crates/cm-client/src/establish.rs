//! Reaching a daemon: connect, start one if none answers, shake hands, and replace a daemon of
//! another version, one an update left running the old program, one that does not answer and
//! runs another copy of the app, or an idle one from an earlier login at the screen, as the
//! options allow.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::Profile;
use cm_platform::ipc::{self, Stream as IpcStream};
use cm_platform::{ProcessIdentity, reap_in_background, spawn_detached};
use cm_proto::method::{self, Method};
use cm_proto::{
    ApiError, ClientHello, ClientKind, ErrorCode, Frame, FrameCodec, HANDSHAKE_TIMEOUT, Hello,
    Mismatch, PROTOCOL_VERSION, Request, ServerHello, ShutdownParams, VERSION, Welcome,
};
use futures::{SinkExt, StreamExt};
use tokio::time::Instant;
use tokio_util::codec::Framed;

use crate::options::ConnectOptions;
use crate::replacement::{Replacement, may_replace, replacement, take_other_login_turn};
use crate::{linked, recovery};

pub(crate) type Connection = Framed<IpcStream, FrameCodec>;

const RETRY_INTERVAL: Duration = Duration::from_millis(50);
/// A daemon that ended before it answered, as one does at once while another holds the lock, is
/// started again after this long.
const RELAUNCH_INTERVAL: Duration = Duration::from_secs(1);
/// How long a replaced daemon may take to stop: its accounts are forced after 15 s (25 s
/// while Claude Desktop is open) and the forced stop takes up to 5 s more.
const REPLACE_TIMEOUT: Duration = Duration::from_secs(45);

/// The daemon this program started last for each socket, until that socket answers. While it
/// runs, another copy would only be held up where it is.
static STARTING: Mutex<BTreeMap<PathBuf, ProcessIdentity>> = Mutex::new(BTreeMap::new());

pub(crate) async fn open(options: &ConnectOptions) -> Result<(Connection, Welcome), ApiError> {
    let mut has_replaced = false;
    let mut first_hang_up: Option<Instant> = None;
    loop {
        let stream = connect_or_launch(options).await?;
        let mut connection = Framed::new(stream, FrameCodec::new());
        let hello = match handshake(&mut connection, options.client).await {
            // It hung up without a word, as one that is ending does: the socket of a killed
            // process still takes connections for a moment after the process is gone. Once it
            // takes no more, another daemon is started.
            Err(error)
                if error.code == ErrorCode::Disconnected
                    && options.startable_program().is_some() =>
            {
                let since = *first_hang_up.get_or_insert_with(Instant::now);
                if since.elapsed() >= options.start_timeout {
                    return Err(error);
                }
                tokio::time::sleep(RETRY_INTERVAL).await;
                continue;
            }
            outcome => outcome?,
        };
        let Some(hello) = hello else {
            // It can't say whether it is busy, and it is no use to anyone: `WhenIdle` replaces
            // it as well, but only when it runs another copy of the app (see `recovery`).
            if has_replaced || !may_replace(options, false) {
                return Err(silent());
            }
            recovery::replace_silent(&connection, options).await?;
            has_replaced = true;
            continue;
        };
        match hello {
            ServerHello::Welcome(welcome) => {
                // Where a plugin leads a linked window is its own affair, in development too.
                let is_other_computers =
                    cm_platform::is_remote_daemon() && !cm_platform::is_linked_window();
                if !is_expected_service(&welcome, is_other_computers) {
                    tracing::warn!(
                        profile = ?welcome.profile,
                        "the socket of a background service on another computer led to a \
                         development one; not using it"
                    );
                    return Err(ApiError::new(
                        ErrorCode::Disconnected,
                        "the background service that answered is not the other computer's",
                    ));
                }
                let reason = if has_replaced {
                    None
                } else {
                    replacement(options, &welcome, cm_platform::login_session())
                };
                match reason {
                    None => return Ok((connection, welcome)),
                    Some(Replacement::Outdated) => tracing::info!(
                        busy = welcome.busy,
                        "replacing a daemon an update left running"
                    ),
                    Some(Replacement::OtherLogin) => {
                        if !take_other_login_turn() {
                            tracing::warn!(
                                pid = welcome.pid,
                                "the background service is from another login again; keeping it"
                            );
                            return Ok((connection, welcome));
                        }
                        tracing::info!(
                            pid = welcome.pid,
                            "restarting an idle background service from an earlier login, which \
                             can no longer reach the window server"
                        );
                    }
                }
            }
            ServerHello::Mismatch(mismatch) => {
                if has_replaced || !may_replace(options, mismatch.busy) {
                    return Err(incompatible(&mismatch));
                }
                tracing::info!(daemon_version = %mismatch.daemon_version, busy = mismatch.busy, "replacing a daemon of another version");
            }
        }
        replace(connection, &options.socket).await?;
        has_replaced = true;
    }
}

/// Whether `welcome` comes from the kind of daemon expected. Another computer's is an installed
/// Claude Manager's, so production; one in development, such as a stray one started here when
/// the tunnel was down, is never used in its place.
fn is_expected_service(welcome: &Welcome, is_remote: bool) -> bool {
    !is_remote || welcome.profile == Profile::Prod
}

/// A connection to a daemon that is there already, once it welcomed `client`.
pub(crate) async fn greet(stream: IpcStream, client: ClientKind) -> Result<Connection, ApiError> {
    let mut connection = Framed::new(stream, FrameCodec::new());
    match handshake(&mut connection, client).await? {
        Some(ServerHello::Welcome(_)) => Ok(connection),
        Some(ServerHello::Mismatch(mismatch)) => Err(incompatible(&mismatch)),
        None => Err(silent()),
    }
}

pub(crate) async fn connect_or_launch(options: &ConnectOptions) -> Result<IpcStream, ApiError> {
    if cm_platform::is_linked_window() {
        return linked::connect(&options.socket).await;
    }
    let deadline = Instant::now() + options.start_timeout;
    let mut last_launch: Option<Instant> = None;
    loop {
        match ipc::connect(&options.socket).await {
            Ok(stream) => {
                starting().remove(&options.socket);
                return Ok(stream);
            }
            Err(error) if is_absent(&error) => {
                let Some(program) = options.startable_program() else {
                    return Err(unreachable(&error));
                };
                if !is_starting(&options.socket)
                    && last_launch.is_none_or(|launched| launched.elapsed() >= RELAUNCH_INTERVAL)
                {
                    launch(program, &options.socket)?;
                    last_launch = Some(Instant::now());
                }
                if Instant::now() >= deadline {
                    return Err(ApiError::new(
                        ErrorCode::Disconnected,
                        "the background service did not start in time",
                    ));
                }
                tokio::time::sleep(RETRY_INTERVAL).await;
            }
            Err(error) => return Err(unreachable(&error)),
        }
    }
}

pub(crate) fn is_absent(error: &io::Error) -> bool {
    is_busy(error)
        || matches!(
            error.kind(),
            io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused | io::ErrorKind::WouldBlock
        )
}

/// Windows: every instance of the pipe is taken for the moment (`ERROR_PIPE_BUSY`).
pub(crate) fn is_busy(error: &io::Error) -> bool {
    cfg!(windows) && error.raw_os_error() == Some(231)
}

/// The daemon outlives this process, so it gets only what it needs from our environment:
/// never tokens or keys that happen to be set in the user's shell.
fn is_daemon_env(key: &OsStr) -> bool {
    key.to_str()
        .is_some_and(|key| daemon_env_name(key, cfg!(windows)))
}

fn daemon_env_name(key: &str, windows: bool) -> bool {
    const KEPT: [&str; 8] = [
        "HOME", "USER", "LOGNAME", "PATH", "SHELL", "TMPDIR", "LANG", "TZ",
    ];
    let matches = |name: &str| {
        if windows {
            key.eq_ignore_ascii_case(name)
        } else {
            key == name
        }
    };
    KEPT.iter().any(|name| matches(name))
        || ["LC_", "CM_"].iter().any(|prefix| {
            if windows {
                key.get(..prefix.len())
                    .is_some_and(|value| value.eq_ignore_ascii_case(prefix))
            } else {
                key.starts_with(prefix)
            }
        })
        || windows
            && [
                "PATHEXT",
                "SYSTEMROOT",
                "WINDIR",
                "TEMP",
                "TMP",
                "USERPROFILE",
                "LOCALAPPDATA",
                "APPDATA",
            ]
            .iter()
            .any(|name| matches(name))
}

fn starting() -> MutexGuard<'static, BTreeMap<PathBuf, ProcessIdentity>> {
    STARTING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the daemon started last for `socket` still runs without having answered.
fn is_starting(socket: &Path) -> bool {
    starting().get(socket).is_some_and(|started| {
        matches!(ProcessIdentity::of(started.pid), Ok(Some(now)) if now.is_same_process(started))
    })
}

fn launch(program: &Path, socket: &Path) -> Result<(), ApiError> {
    let pid = spawn_detached(program, &[OsStr::new("run")], is_daemon_env).map_err(|error| {
        ApiError::internal(format!(
            "could not start the background service {}: {error}",
            program.display()
        ))
    })?;
    tracing::debug!(pid, "started the daemon");
    // Before it is reaped, when its number could be another's.
    match ProcessIdentity::of(pid) {
        Ok(Some(daemon)) => starting().insert(socket.to_owned(), daemon),
        _ => starting().remove(socket),
    };
    reap_in_background(pid);
    Ok(())
}

/// The daemon's answer, or `None` when it accepted the connection but said nothing in time.
pub(crate) async fn handshake(
    connection: &mut Connection,
    client: ClientKind,
) -> Result<Option<ServerHello>, ApiError> {
    let hello = ClientHello::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        client,
        version: VERSION.to_owned(),
    });
    send(connection, &hello).await?;
    let Ok(reply) = tokio::time::timeout(HANDSHAKE_TIMEOUT, connection.next()).await else {
        return Ok(None);
    };
    match reply {
        Some(Ok(frame)) => match frame.decode_control::<ServerHello>() {
            Some(Ok(hello)) => Ok(Some(hello)),
            Some(Err(error)) => Err(ApiError::new(
                ErrorCode::IncompatibleVersion,
                format!("unexpected handshake: {error}"),
            )),
            None => Err(ApiError::new(
                ErrorCode::IncompatibleVersion,
                "unexpected handshake frame",
            )),
        },
        Some(Err(error)) => Err(ApiError::new(ErrorCode::Disconnected, error.to_string())),
        None => Err(ApiError::disconnected()),
    }
}

/// A daemon that accepted the connection but did not answer the handshake.
pub(crate) fn silent() -> ApiError {
    ApiError::new(
        ErrorCode::Disconnected,
        "the background service did not answer",
    )
}

/// Asks the daemon to stop (with its accounts, if any), then waits until it is gone.
pub(crate) async fn replace(mut connection: Connection, socket: &Path) -> Result<(), ApiError> {
    let params = serde_json::to_value(ShutdownParams { force: true })
        .map_err(|error| ApiError::internal(error.to_string()))?;
    let request = Request {
        id: 1,
        method: method::SystemShutdown::NAME.to_owned(),
        params,
    };
    send(&mut connection, &request).await?;
    let deadline = Instant::now() + REPLACE_TIMEOUT;
    // The daemon answers, then closes the connection.
    let _ = tokio::time::timeout_at(deadline, async {
        while let Some(Ok(_)) = connection.next().await {}
    })
    .await;
    while Instant::now() < deadline {
        match ipc::connect(socket).await {
            Err(error) if is_absent(&error) => return Ok(()),
            _ => tokio::time::sleep(RETRY_INTERVAL).await,
        }
    }
    Err(ApiError::new(
        ErrorCode::Busy,
        "the background service being replaced did not stop",
    ))
}

pub(crate) async fn send(
    connection: &mut Connection,
    message: &impl serde::Serialize,
) -> Result<(), ApiError> {
    let frame = Frame::control(message).map_err(|error| ApiError::internal(error.to_string()))?;
    connection
        .send(frame)
        .await
        .map_err(|error| ApiError::new(ErrorCode::Disconnected, error.to_string()))
}

fn incompatible(mismatch: &Mismatch) -> ApiError {
    ApiError::new(
        ErrorCode::IncompatibleVersion,
        format!(
            "the background service speaks protocol {} (version {}), this program speaks {PROTOCOL_VERSION}",
            mismatch.protocol, mismatch.daemon_version
        ),
    )
    .with_param("daemonVersion", &mismatch.daemon_version)
}

pub(crate) fn unreachable(error: &io::Error) -> ApiError {
    ApiError::new(
        ErrorCode::Disconnected,
        format!("could not reach the background service: {error}"),
    )
}

#[cfg(test)]
mod tests {
    use super::{daemon_env_name, is_daemon_env, is_expected_service};
    use cm_model::{Language, Profile};
    use cm_proto::Welcome;
    use std::ffi::OsStr;

    fn welcome(profile: Profile) -> Welcome {
        Welcome {
            protocol: cm_proto::PROTOCOL_VERSION,
            daemon_version: cm_proto::VERSION.to_owned(),
            pid: 4242,
            profile,
            language: Language::En,
            outdated: false,
            busy: false,
            login: None,
        }
    }

    #[test]
    fn another_computers_service_is_a_production_one() {
        assert!(is_expected_service(&welcome(Profile::Prod), true));
        assert!(!is_expected_service(&welcome(Profile::Dev), true));
        for profile in [Profile::Dev, Profile::Prod] {
            assert!(is_expected_service(&welcome(profile), false), "{profile:?}");
        }
    }

    #[test]
    fn windows_daemon_keeps_command_lookup_without_shell_tokens() {
        let names = [
            "Path",
            "PATHEXT",
            "SystemRoot",
            "USERPROFILE",
            "LC_CTYPE",
            "CM_HOME",
            "ANTHROPIC_API_KEY",
            "OPENAI_API_KEY",
            "AWS_SECRET_ACCESS_KEY",
            "GITHUB_TOKEN",
        ];
        let kept: Vec<_> = names
            .into_iter()
            .filter(|name| daemon_env_name(name, true))
            .collect();
        assert_eq!(
            kept,
            [
                "Path",
                "PATHEXT",
                "SystemRoot",
                "USERPROFILE",
                "LC_CTYPE",
                "CM_HOME"
            ]
        );
        for name in [
            "PATH",
            "path",
            "pAtH",
            "PathExt",
            "systemroot",
            "cm_home",
            "lc_ctype",
        ] {
            assert!(daemon_env_name(name, true), "{name}");
        }
    }

    #[test]
    fn unix_daemon_environment_remains_case_sensitive() {
        for name in ["PATH", "HOME", "LC_CTYPE", "CM_HOME"] {
            assert!(daemon_env_name(name, false), "{name}");
        }
        for name in [
            "Path",
            "path",
            "PATHEXT",
            "pathext",
            "SystemRoot",
            "USERPROFILE",
            "cm_home",
            "lc_ctype",
        ] {
            assert!(!daemon_env_name(name, false), "{name}");
        }
    }

    #[test]
    fn names_outside_the_allowlist_stay_private_on_both_platforms() {
        for windows in [false, true] {
            for name in [
                "",
                "TOKEN",
                "API_TOKEN",
                "Anthropic_Api_Key",
                "PATH_TOKEN",
                "PATHEXT_SECRET",
                "LCX_SECRET",
                "CMX_SECRET",
                "\u{00e9}KEY",
            ] {
                assert!(!daemon_env_name(name, windows), "{name}");
            }
        }
        for name in ["PATH", "HOME", "LC_CTYPE", "CM_HOME", "OPENAI_API_KEY"] {
            assert_eq!(
                is_daemon_env(OsStr::new(name)),
                daemon_env_name(name, cfg!(windows))
            );
        }
    }
}
