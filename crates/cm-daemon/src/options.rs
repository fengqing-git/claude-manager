use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_instance::ExitIpService;
use cm_model::Profile;
#[cfg(feature = "fake")]
use cm_platform::MemoryStore;
use cm_platform::{
    AppLaunch, EnvOverride, KeychainStore, OpenAppError, Paths, PathsError, SecretStore,
    env_override,
};
use cm_vm::Hypervisor;

use crate::auth::{Membership, ServerConfig};
use crate::releases::ReleaseConfig;

/// How accounts are run.
#[derive(Clone)]
pub enum RuntimeChoice {
    /// Starting an account fails with `virtualization_unavailable`.
    Unavailable,
    /// Linux VMs on QEMU: through the `cm-vmhelper` found next to the daemon (or at
    /// `$CM_VMHELPER`, outside the installed app) on macOS, the signed runtime on Windows.
    Virtualization,
    /// Linux VMs on the given hypervisor; tests use cm-instance's fake one.
    Hypervisor(Arc<dyn Hypervisor>),
    /// Simulated accounts whose sessions run on the host. Development and tests only.
    #[cfg(all(feature = "fake", unix))]
    Fake,
}

impl fmt::Debug for RuntimeChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unavailable => "Unavailable",
            Self::Virtualization => "Virtualization",
            Self::Hypervisor(_) => "Hypervisor",
            #[cfg(all(feature = "fake", unix))]
            Self::Fake => "Fake",
        })
    }
}

/// Services on the internet the daemon uses; tests point them at local stand-ins.
#[derive(Debug, Clone, Default)]
pub struct Endpoints {
    /// Where proxy checks look up the exit address.
    pub exit_ip: ExitIpService,
    /// Shared city/time zone metadata for proxy checks.
    pub geolocation: cm_instance::GeolocationService,
    /// The Claude Manager account server, which decides what may start.
    pub membership: Membership,
    /// Where new versions of the app and the Linux image are published.
    pub releases: ReleaseConfig,
}

impl Endpoints {
    /// No account server and no release site: everything may start, and nothing can be
    /// downloaded. An address that nobody has stands for Claude's own site. For tests of other
    /// features only.
    #[cfg(feature = "fake")]
    pub fn unchecked() -> Self {
        let claude_url = url::Url::parse("http://198.51.100.200/");
        Self {
            exit_ip: ExitIpService {
                claude_url: claude_url.expect("constant URL is valid"),
                ..ExitIpService::default()
            },
            membership: Membership::Unchecked,
            releases: ReleaseConfig::disabled(),
            ..Self::default()
        }
    }
}

/// Opens the app with this bundle id, to the front or out of the way.
pub type AppOpener = Arc<dyn Fn(&str, AppLaunch) -> Result<(), OpenAppError> + Send + Sync>;

/// Durations and costs that tests shrink.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// Length of each simulated boot or shutdown step.
    pub fake_step: Duration,
    /// What one minute of the idle-stop preference lasts.
    pub idle_unit: Duration,
    /// How long accounts may take to stop gracefully when the daemon shuts down.
    pub stop_timeout: Duration,
    /// scrypt work factor (log2 of its cost) for new backups.
    pub backup_work_factor: u8,
    /// How often shared folders that could not be used are looked at again, such as one on a
    /// disk mounted after the daemon started.
    pub folder_recheck: Duration,
    /// How where proxies exit is found out, for the accounts whose time zone follows it.
    pub region: RegionTiming,
}

/// When the daemon asks where a proxy exits (`docs/proxies.md`〈時區與語言跟隨代理〉).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionTiming {
    /// How long a start tries before it fails, while the time zone is not confirmed.
    pub start_limit: Duration,
    /// How long a start waits for the app to say whether an account from before the daemon
    /// kept it follows its proxy.
    pub word_limit: Duration,
    /// How often the proxy of a running account is asked again.
    pub interval: Duration,
    /// The waits after answers that failed, in turn; then `interval` again.
    pub retries: [Duration; 5],
    /// An answer this recent is still good for an account that starts.
    pub fresh: Duration,
    /// How long what Claude's own site told counts while nothing says otherwise, so that it is
    /// asked as seldom as possible.
    pub claude_interval: Duration,
}

impl Default for RegionTiming {
    fn default() -> Self {
        Self {
            start_limit: Duration::from_secs(45),
            word_limit: Duration::from_secs(10),
            interval: Duration::from_secs(5 * 60),
            retries: [2, 5, 10, 30, 60].map(Duration::from_secs),
            fresh: Duration::from_secs(30),
            claude_interval: Duration::from_secs(60 * 60),
        }
    }
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            fake_step: Duration::from_millis(100),
            idle_unit: Duration::from_secs(60),
            stop_timeout: Duration::from_secs(15),
            backup_work_factor: crate::backup::WORK_FACTOR,
            folder_recheck: Duration::from_secs(5),
            region: RegionTiming::default(),
        }
    }
}

pub struct Options {
    pub paths: Paths,
    pub runtime: RuntimeChoice,
    pub secrets: Arc<dyn SecretStore>,
    /// The user's home folder, which folder rules protect and whose Claude Code conversations
    /// can be shared.
    pub home: PathBuf,
    pub timing: Timing,
    pub shortcuts: ShortcutOptions,
    pub endpoints: Endpoints,
    /// Brings the app forward when Claude Code asks for a sign-in and no app window is
    /// listening. Tests record the request instead of opening anything.
    pub open_app: AppOpener,
}

/// Where the terminal commands and the SSH settings go, and which programs are asked about
/// them. Tests point this at a temporary home folder so the user's own shell files and SSH
/// settings are never touched.
#[derive(Debug, Clone)]
pub struct ShortcutOptions {
    /// The home folder holding `~/.local`, `~/.ssh` and the shell startup files.
    pub home: PathBuf,
    /// The login shell; `None` reads it from the user database.
    pub shell: Option<PathBuf>,
    /// The `cm` program the commands link to and SSH connections go through; `None` when it
    /// can't be found.
    pub program: Option<PathBuf>,
    /// The `ssh` program that checks and tests SSH access; `None` is the one that comes with
    /// the system. That one always reads the user's own settings, so tests give a stand-in.
    pub ssh: Option<PathBuf>,
}

impl ShortcutOptions {
    /// The given home folder, the login shell, and the `cm` next to this program, which is
    /// where the app bundle and the build folder both keep it.
    pub fn for_user(home: PathBuf) -> Self {
        Self {
            home,
            shell: None,
            program: sibling_program(),
            ssh: None,
        }
    }
}

fn sibling_program() -> Option<PathBuf> {
    let current = std::env::current_exe().ok()?;
    let current = std::fs::canonicalize(&current).unwrap_or(current);
    // Windows spells canonical paths `\\?\C:\...`; the preferences record the plain one.
    let current = cm_platform::without_verbatim_prefix(&current);
    Some(cm_platform::command_path(current.parent()?, "cm"))
}

impl Options {
    /// Reads `CM_PROFILE`, `CM_HOME`, `CM_RUNTIME`, and `CM_SECRETS`, all of which the
    /// installed app ignores (see `cm_platform::env_override`); the home folder comes from the
    /// user database, never from `$HOME`. Call it once logging is set up: ignored settings are
    /// logged.
    pub fn from_env() -> Result<Self, PathsError> {
        cm_platform::warn_about_ignored_overrides();
        let paths = Paths::from_env()?;
        let home = cm_platform::user_home_dir().map_err(PathsError::NoHome)?;
        let secrets = secrets_from_env(&paths);
        let runtime = runtime_from_env(paths.profile());
        Ok(Self {
            paths,
            runtime,
            secrets,
            shortcuts: ShortcutOptions::for_user(home.clone()),
            home,
            timing: Timing::default(),
            endpoints: Endpoints {
                membership: Membership::Server(server_from_env()),
                ..Endpoints::default()
            },
            open_app: Arc::new(cm_platform::open_app),
        })
    }
}

/// The account server this build names, or the one `CM_SERVER_URL` and `CM_SERVER_KEYS` name
/// outside the installed app. A bad override is reported and ignored.
fn server_from_env() -> ServerConfig {
    match ServerConfig::from_env() {
        Ok(config) => config,
        Err(error) => {
            tracing::error!(error = %crate::errors::Chain(&error), "ignoring the account server override");
            ServerConfig::built_in().expect("this build's account server configuration is valid")
        }
    }
}

/// The login keychain. Development builds with the simulated runtime accept
/// `CM_SECRETS=memory`, which keeps credentials in memory until the daemon stops, so manual
/// tests never touch the keychain; anything else falls back to the keychain. On macOS every
/// keychain call is noted in the run folder, so the app can tell a daemon waiting for the
/// person to answer a keychain prompt from one that hangs.
fn secrets_from_env(paths: &Paths) -> Arc<dyn SecretStore> {
    let profile = paths.profile();
    let requested = setting(EnvOverride::Secrets);
    match requested.as_deref() {
        None | Some("" | "keychain") => {}
        #[cfg(feature = "fake")]
        Some("memory") if profile == Profile::Dev => {
            tracing::warn!("proxy credentials are kept in memory only (CM_SECRETS=memory)");
            return Arc::new(MemoryStore::new());
        }
        Some(other) => {
            tracing::warn!(
                store = other,
                "this build keeps secrets only in the keychain"
            );
        }
    }
    let store = KeychainStore::new(profile.app_id());
    #[cfg(target_os = "macos")]
    let store = store.with_wait_note(cm_platform::KeychainWait::new(paths.keychain_wait_file()));
    Arc::new(store)
}

/// Real VMs unless `CM_RUNTIME` asks for `none` or, in development builds with the simulated
/// runtime, `fake`.
fn runtime_from_env(profile: Profile) -> RuntimeChoice {
    let requested = setting(EnvOverride::Runtime);
    match requested.as_deref() {
        None | Some("" | "vm") => RuntimeChoice::Virtualization,
        Some("none") => RuntimeChoice::Unavailable,
        Some("fake") if profile == Profile::Prod => {
            tracing::warn!("the simulated runtime is only available in the dev profile");
            RuntimeChoice::Unavailable
        }
        #[cfg(all(feature = "fake", unix))]
        Some("fake") => RuntimeChoice::Fake,
        Some(other) => {
            tracing::warn!(
                runtime = other,
                "this build does not include the requested runtime"
            );
            RuntimeChoice::Unavailable
        }
    }
}

fn setting(setting: EnvOverride) -> Option<String> {
    env_override(setting).map(|value| value.to_string_lossy().into_owned())
}
