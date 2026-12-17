use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_platform::{EnvOverride, Paths, env_override};
use cm_proto::{ApiError, ClientKind};

/// How long `connect` keeps trying while a daemon starts.
const START_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub struct ConnectOptions {
    pub client: ClientKind,
    pub socket: PathBuf,
    /// The `cm-daemon` program to start when no daemon answers; `None` never starts one.
    pub daemon_program: Option<PathBuf>,
    pub start_timeout: Duration,
    /// When to stop a running daemon of another version, or one an update left running the
    /// old program, and start `daemon_program` instead.
    pub replace: Replace,
}

/// When a client may replace the running daemon (it needs a `daemon_program` either way).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replace {
    /// Never: a daemon of another version fails the connection; an outdated one is used.
    Never,
    /// Only while no account runs.
    WhenIdle,
    /// Even while accounts run; they stop.
    Always,
}

impl ConnectOptions {
    /// The socket for the current profile (`CM_PROFILE`, `CM_HOME`), starting the daemon from
    /// `$CM_DAEMON_BIN` or, by default, the `cm-daemon` next to the current program. With
    /// `CM_REMOTE_DAEMON` the socket leads to a daemon on another computer, which is only ever
    /// connected to. The installed app ignores all four (see `cm_platform::env_override`). In
    /// a linked window, the endpoint it took over ([`crate::take_linked_window`]).
    pub fn from_env(client: ClientKind) -> Result<Self, ApiError> {
        if cm_platform::is_linked_window() {
            return Ok(Self::existing(client, crate::linked::socket()?));
        }
        let paths = Paths::from_env().map_err(|error| ApiError::internal(error.to_string()))?;
        paths
            .check_socket_path()
            .map_err(|error| ApiError::internal(error.to_string()))?;
        if cm_platform::is_remote_daemon() {
            return Ok(Self::existing(client, paths.socket()));
        }
        Ok(Self {
            client,
            socket: paths.socket(),
            daemon_program: Some(daemon_program()),
            start_timeout: START_TIMEOUT,
            replace: Replace::WhenIdle,
        })
    }

    /// Connects to an already running daemon at `socket` only.
    pub fn existing(client: ClientKind, socket: PathBuf) -> Self {
        Self {
            client,
            socket,
            daemon_program: None,
            start_timeout: START_TIMEOUT,
            replace: Replace::Never,
        }
    }

    /// The program to start the daemon with, or to replace it with. None for a daemon on another
    /// computer (`CM_REMOTE_DAEMON`), whatever the options say: no client starts one here in its
    /// place, nor stops the one there.
    pub(crate) fn startable_program(&self) -> Option<&Path> {
        self.daemon_program
            .as_deref()
            .filter(|_| !cm_platform::is_remote_daemon())
    }
}

fn daemon_program() -> PathBuf {
    if let Some(program) =
        env_override(EnvOverride::DaemonProgram).filter(|value| !value.is_empty())
    {
        return PathBuf::from(program);
    }
    std::env::current_exe()
        .ok()
        .and_then(|exe| sibling_daemon(&exe))
        .unwrap_or_else(|| PathBuf::from(daemon_name()))
}

fn daemon_name() -> &'static str {
    if cfg!(windows) {
        "cm-daemon.exe"
    } else {
        "cm-daemon"
    }
}

/// The `cm-daemon` next to the real program. Started as a `claudeN` link, the current program
/// is the link itself, which lives in another folder. On Windows the commands are copies of
/// the program, so a copy finds the daemon in the folder the installer recorded instead.
fn sibling_daemon(exe: &Path) -> Option<PathBuf> {
    // The daemon later reports the spelling it was started through as its own location.
    let real = cm_platform::without_verbatim_prefix(
        &std::fs::canonicalize(exe).unwrap_or_else(|_| exe.to_owned()),
    );
    let sibling = real.parent()?.join(daemon_name());
    if !sibling.is_file()
        && let Some(installed) = installed_daemon()
    {
        return Some(installed);
    }
    Some(sibling)
}

#[cfg(windows)]
fn installed_daemon() -> Option<PathBuf> {
    cm_platform::installed_app_dir()
        .map(|dir| dir.join(daemon_name()))
        .filter(|daemon| daemon.is_file())
}

#[cfg(not(windows))]
fn installed_daemon() -> Option<PathBuf> {
    None
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn finds_the_daemon_next_to_the_program_a_link_points_at() {
        let dir = tempfile::TempDir::new().unwrap();
        let app = dir.path().join("app");
        let bin = dir.path().join("bin");
        std::fs::create_dir(&app).unwrap();
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(app.join("cm"), "").unwrap();
        symlink(app.join("cm"), bin.join("claude1")).unwrap();

        let expected = std::fs::canonicalize(&app).unwrap().join(daemon_name());
        assert_eq!(sibling_daemon(&bin.join("claude1")), Some(expected.clone()));
        assert_eq!(sibling_daemon(&app.join("cm")), Some(expected));
    }
}
