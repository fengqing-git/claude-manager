//! Where the daemon keeps its data, logs, and runtime files.

#[cfg(unix)]
use std::fs::{self, DirBuilder, Permissions};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

use cm_model::{InstanceId, Profile};
use thiserror::Error;

use crate::home::user_home_dir;
use crate::overrides::{EnvOverride, env_override};

/// macOS limits `sockaddr_un.sun_path` to 104 bytes including the terminating NUL.
const MAX_SOCKET_PATH: usize = 103;

#[derive(Debug, Error)]
pub enum PathsError {
    #[error("CM_PROFILE must be \"dev\" or \"prod\", not {0:?}")]
    InvalidProfile(String),
    #[error("could not determine the home folder")]
    NoHome(#[source] std::io::Error),
    #[error("CM_HOME must be an absolute path, not {0:?}")]
    RelativeHome(PathBuf),
    #[error("the socket path {path} is {len} bytes; the limit is {MAX_SOCKET_PATH}")]
    SocketPathTooLong { path: PathBuf, len: usize },
    #[error("could not create {path}")]
    Create {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// The installed app always uses production. Outside a bundle, `CM_PROFILE` can override
/// the default: development for debug builds and production for release builds.
pub fn profile_from_env() -> Result<Profile, PathsError> {
    if crate::overrides::is_installed_app() {
        return Ok(Profile::Prod);
    }
    match env_override(EnvOverride::Profile) {
        Some(value) => match value.to_str() {
            Some("dev") => Ok(Profile::Dev),
            Some("prod") => Ok(Profile::Prod),
            _ => Err(PathsError::InvalidProfile(
                value.to_string_lossy().into_owned(),
            )),
        },
        None if cfg!(debug_assertions) => Ok(Profile::Dev),
        None => Ok(Profile::Prod),
    }
}

/// The locations for one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    profile: Profile,
    data: PathBuf,
    logs: PathBuf,
    cache: PathBuf,
}

impl Paths {
    /// Resolves locations from `CM_PROFILE` and `CM_HOME` (both ignored by the installed
    /// app), and otherwise the home folder in the user database.
    pub fn from_env() -> Result<Self, PathsError> {
        let profile = profile_from_env()?;
        match env_override(EnvOverride::Home) {
            Some(root) if !root.is_empty() => {
                let root = PathBuf::from(root);
                if !root.is_absolute() {
                    return Err(PathsError::RelativeHome(root));
                }
                Ok(Self::with_root(profile, root))
            }
            _ => {
                let home = user_home_dir().map_err(PathsError::NoHome)?;
                Ok(Self::standard(profile, &home))
            }
        }
    }

    /// The standard macOS locations under `home`.
    pub fn standard(profile: Profile, home: &Path) -> Self {
        #[cfg(windows)]
        return Self::with_root(
            profile,
            home.join("AppData").join("Local").join(profile.app_id()),
        );
        #[cfg(unix)]
        let library = home.join("Library");
        #[cfg(unix)]
        Self {
            profile,
            data: library.join("Application Support").join(profile.app_id()),
            logs: library.join("Logs").join(profile.app_id()),
            cache: library.join("Caches").join(profile.app_id()),
        }
    }

    /// Everything under one folder, with logs in `<root>/logs` and caches in `<root>/cache`;
    /// used for tests and spikes.
    pub fn with_root(profile: Profile, root: PathBuf) -> Self {
        Self {
            profile,
            logs: root.join("logs"),
            cache: root.join("cache"),
            data: root,
        }
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    pub fn log_dir(&self) -> &Path {
        &self.logs
    }

    /// Files that can be made again.
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    pub fn state_db(&self) -> PathBuf {
        self.data.join("state.db")
    }

    pub fn daemon_state(&self) -> PathBuf {
        self.data.join("daemon-state.json")
    }

    pub fn components_dir(&self) -> PathBuf {
        self.data.join("components")
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.data.join("downloads")
    }

    pub fn instances_dir(&self) -> PathBuf {
        self.data.join("instances")
    }

    pub fn instance_dir(&self, id: InstanceId) -> PathBuf {
        self.instances_dir().join(id.to_string())
    }

    pub fn conversations_dir(&self) -> PathBuf {
        self.data.join("conversations")
    }

    pub fn trash_dir(&self) -> PathBuf {
        self.data.join("trash")
    }

    pub fn run_dir(&self) -> PathBuf {
        self.data.join("run")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.run_dir().join("daemon.lock")
    }

    pub fn pid_file(&self) -> PathBuf {
        self.run_dir().join("daemon.pid")
    }

    pub fn socket(&self) -> PathBuf {
        self.run_dir().join("cm.sock")
    }

    /// Where one granted session listens: `g` and the first six hexadecimal digits of its id. As
    /// long as the socket's own name, so it fits in a socket address wherever that does.
    pub fn grant_socket(&self, grant: uuid::Uuid) -> PathBuf {
        let digits: String = grant.simple().to_string().chars().take(6).collect();
        self.run_dir().join(format!("g{digits}"))
    }

    /// Present while the daemon is inside a keychain call (see [`crate::KeychainWait`]).
    pub fn keychain_wait_file(&self) -> PathBuf {
        self.run_dir().join("keychain-wait")
    }

    /// Records of child processes, used to clean up after a crash.
    pub fn pids_dir(&self) -> PathBuf {
        self.run_dir().join("pids")
    }

    /// Where a plugin listens for one linked window: `w` and the first six hexadecimal digits
    /// of `window`. As long as the socket's own name, so it fits in a socket address wherever
    /// that does.
    pub fn linked_window_socket(&self, window: uuid::Uuid) -> PathBuf {
        let digits: String = window.simple().to_string().chars().take(6).collect();
        self.run_dir().join(format!("w{digits}"))
    }

    /// Fails when the socket path does not fit in a Unix socket address.
    pub fn check_socket_path(&self) -> Result<(), PathsError> {
        let path = self.socket();
        let len = path.as_os_str().len();
        if cfg!(unix) && len > MAX_SOCKET_PATH {
            return Err(PathsError::SocketPathTooLong { path, len });
        }
        Ok(())
    }

    /// Creates every folder, readable by the current user only.
    pub fn create_all(&self) -> Result<(), PathsError> {
        let folders = [
            self.data.clone(),
            self.logs.clone(),
            self.components_dir(),
            self.downloads_dir(),
            self.instances_dir(),
            self.conversations_dir(),
            self.trash_dir(),
            self.run_dir(),
            self.pids_dir(),
        ];
        for folder in folders {
            create_private_dir(&folder)?;
        }
        Ok(())
    }
}

/// Creates `path` and any missing parents with mode 0700, and tightens an existing folder. On
/// Windows, where tightening goes through everything in it, one that is private already is not
/// written.
pub fn create_private_dir(path: &Path) -> Result<(), PathsError> {
    let failed = |source| PathsError::Create {
        path: path.to_owned(),
        source,
    };
    #[cfg(windows)]
    return crate::windows::security::private_directory(path).map_err(failed);
    #[cfg(unix)]
    create_private_dir_if_missing(path)?;
    #[cfg(unix)]
    fs::set_permissions(path, Permissions::from_mode(0o700)).map_err(failed)
}

/// Creates `path` and any missing parents as `create_private_dir` does, and never changes a
/// folder that is there already, whoever else can use it. On Windows such a folder has to be a
/// real one that can be listed, and to belong to the user or to the Administrators group.
pub fn create_private_dir_if_missing(path: &Path) -> Result<(), PathsError> {
    let failed = |source| PathsError::Create {
        path: path.to_owned(),
        source,
    };
    #[cfg(windows)]
    return crate::windows::security::private_directory_if_missing(path).map_err(failed);
    #[cfg(unix)]
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(failed)
}

/// Creates one new folder for the current user only. Its parent must exist, and nothing may be
/// at `path` yet.
pub fn create_private_dir_new(path: &Path) -> Result<(), PathsError> {
    new_private_dir(path).map_err(|source| PathsError::Create {
        path: path.to_owned(),
        source,
    })
}

pub(crate) fn new_private_dir(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    return crate::windows::security::private_directory_new(path);
    #[cfg(unix)]
    DirBuilder::new().mode(0o700).create(path)
}

/// `path` without the `\\?\` that Windows puts before canonical paths and reports for programs
/// started through one, as in `\\?\D:\Claude Manager`; any other spelling is unchanged.
pub fn without_verbatim_prefix(path: &Path) -> PathBuf {
    match path.to_str().and_then(|text| text.strip_prefix(r"\\?\")) {
        Some(rest) if matches!(rest.as_bytes(), [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()) => {
            PathBuf::from(rest)
        }
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod verbatim_tests {
    use super::*;

    #[test]
    fn verbatim_drive_paths_lose_their_prefix_only() {
        assert_eq!(
            without_verbatim_prefix(Path::new(r"\\?\D:\Claude Manager\cm-daemon.exe")),
            Path::new(r"D:\Claude Manager\cm-daemon.exe")
        );
        for kept in [
            r"D:\Claude Manager",
            r"\\?\UNC\server\share\cm-daemon.exe",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\Claude Manager",
            "/Applications/Claude Manager.app/Contents/MacOS/cm-daemon",
        ] {
            assert_eq!(without_verbatim_prefix(Path::new(kept)), Path::new(kept));
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;

    use super::*;

    #[test]
    fn standard_locations_follow_the_profile() {
        let paths = Paths::standard(Profile::Dev, Path::new("/Users/alice"));
        assert_eq!(
            paths.data_dir(),
            Path::new("/Users/alice/Library/Application Support/dev.zoe.claude-manager.dev")
        );
        assert_eq!(
            paths.log_dir(),
            Path::new("/Users/alice/Library/Logs/dev.zoe.claude-manager.dev")
        );
        assert_eq!(
            paths.cache_dir(),
            Path::new("/Users/alice/Library/Caches/dev.zoe.claude-manager.dev")
        );
        assert_eq!(
            paths.socket(),
            Path::new(
                "/Users/alice/Library/Application Support/dev.zoe.claude-manager.dev/run/cm.sock"
            )
        );
        assert!(paths.check_socket_path().is_ok());
    }

    #[test]
    fn a_custom_root_holds_the_logs_too() {
        let paths = Paths::with_root(Profile::Prod, PathBuf::from("/tmp/cm"));
        assert_eq!(paths.log_dir(), Path::new("/tmp/cm/logs"));
        assert_eq!(paths.cache_dir(), Path::new("/tmp/cm/cache"));
        assert_eq!(paths.state_db(), Path::new("/tmp/cm/state.db"));
    }

    #[test]
    fn a_granted_session_listens_beside_the_daemon_under_no_longer_a_name() {
        let paths = Paths::with_root(Profile::Prod, PathBuf::from("/tmp/cm"));
        let grant = uuid::Uuid::from_u128(0x0b9c_2f5e_3c53_4f0e_9a3c_7d1f_0c6a_2b11);
        assert_eq!(paths.grant_socket(grant), paths.run_dir().join("g0b9c2f"));
        assert_eq!(
            paths.grant_socket(grant).as_os_str().len(),
            paths.socket().as_os_str().len()
        );
    }

    #[test]
    fn rejects_socket_paths_that_do_not_fit() {
        let root = PathBuf::from("/").join("x".repeat(100));
        let paths = Paths::with_root(Profile::Dev, root);
        assert!(matches!(
            paths.check_socket_path(),
            Err(PathsError::SocketPathTooLong { .. })
        ));
    }

    #[test]
    fn a_new_private_folder_never_makes_parents_or_reuses_what_is_there() {
        let dir = tempfile::TempDir::new().unwrap();
        let kind = |path: &Path| match create_private_dir_new(path) {
            Err(PathsError::Create { source, .. }) => Some(source.kind()),
            _ => None,
        };
        let folder = dir.path().join("location");
        assert_eq!(kind(&folder), None);
        assert_eq!(fs::metadata(&folder).unwrap().mode() & 0o777, 0o700);
        assert_eq!(kind(&folder), Some(std::io::ErrorKind::AlreadyExists));
        assert_eq!(
            kind(&dir.path().join("unplugged/location")),
            Some(std::io::ErrorKind::NotFound)
        );
        assert!(!dir.path().join("unplugged").exists());
    }

    #[test]
    fn creates_private_folders() {
        let dir = tempfile::TempDir::new().unwrap();
        let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
        paths.create_all().unwrap();
        for folder in [
            paths.data_dir().to_owned(),
            paths.pids_dir(),
            paths.trash_dir(),
        ] {
            let mode = fs::metadata(&folder).unwrap().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", folder.display());
        }
    }

    #[test]
    fn a_folder_that_only_has_to_be_there_keeps_its_permissions() {
        let mode = |path: &Path| fs::metadata(path).unwrap().mode() & 0o777;
        let dir = tempfile::TempDir::new().unwrap();
        let folder = dir.path().join("parent").join("library");
        create_private_dir_if_missing(&folder).unwrap();
        assert_eq!(mode(&folder), 0o700);
        assert_eq!(mode(folder.parent().unwrap()), 0o700);

        fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();
        create_private_dir_if_missing(&folder).unwrap();
        assert_eq!(mode(&folder), 0o755);
        create_private_dir(&folder).unwrap();
        assert_eq!(mode(&folder), 0o700);
    }

    #[test]
    fn a_file_is_not_taken_for_a_private_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let file = dir.path().join("file");
        fs::write(&file, b"x").unwrap();
        for result in [
            create_private_dir(&file),
            create_private_dir_if_missing(&file),
        ] {
            assert!(matches!(result, Err(PathsError::Create { .. })));
        }
    }
}
