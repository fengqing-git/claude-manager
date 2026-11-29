use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};

use super::bundle::Bundle;

/// What Windows programs expect to find; nothing else of the daemon's environment is passed.
const KEPT_ENVIRONMENT: [&str; 20] = [
    "ALLUSERSPROFILE",
    "APPDATA",
    "COMPUTERNAME",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "CommonProgramW6432",
    "HOMEDRIVE",
    "HOMEPATH",
    "LOCALAPPDATA",
    "NUMBER_OF_PROCESSORS",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "SystemDrive",
    "USERDOMAIN",
    "USERNAME",
    "USERPROFILE",
];

/// What a start needs from the profile folder before the core can run in it.
pub(super) enum Preparation {
    CreateProfile,
    /// A maintenance run only ever works on a private copy made beforehand.
    ExistingCopy,
}

/// Sets a flag when the caller stops waiting, including when its future is dropped.
struct Abandoned(Arc<AtomicBool>);

impl Drop for Abandoned {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn interrupted() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "browser start was abandoned")
}

/// Starts the core on a blocking thread, which outlives a dropped caller: it then changes nothing
/// if it has not reached the spawn yet, and otherwise tokio drops its `BrowserChild`, ending it.
pub(super) async fn start_detached(
    bundle: Arc<Bundle>,
    profile: PathBuf,
    control: File,
    network: File,
    preparation: Preparation,
) -> io::Result<BrowserChild> {
    let abandoned = Arc::new(AtomicBool::new(false));
    let _waiting = Abandoned(Arc::clone(&abandoned));
    tokio::task::spawn_blocking(move || {
        prepare_and_start(
            &abandoned,
            &bundle,
            &profile,
            &control,
            &network,
            preparation,
        )
    })
    .await
    .map_err(io::Error::other)?
}

fn prepare_and_start(
    abandoned: &AtomicBool,
    bundle: &Bundle,
    profile: &Path,
    control: &File,
    network: &File,
    preparation: Preparation,
) -> io::Result<BrowserChild> {
    if abandoned.load(Ordering::Acquire) {
        return Err(interrupted());
    }
    match preparation {
        Preparation::CreateProfile => {
            cm_platform::create_private_dir(profile).map_err(io::Error::other)?;
        }
        Preparation::ExistingCopy => cm_platform::check_private_directory(profile)?,
    }
    crate::browser::journals::recover(profile);
    if abandoned.load(Ordering::Acquire) {
        return Err(interrupted());
    }
    start(bundle, profile, control, network)
}

fn start(
    bundle: &Bundle,
    profile: &Path,
    control: &File,
    network: &File,
) -> io::Result<BrowserChild> {
    // Canonical snapshot paths are verbatim, a spelling Chromium's path handling does not expect.
    let profile = cm_platform::without_verbatim_prefix(profile);
    let temporary = profile.join("tmp");
    cm_platform::create_private_dir(&temporary).map_err(io::Error::other)?;
    bundle.unchanged()?;
    let mut command = Command::new(&bundle.main);
    command
        .arg(profile_switch(&profile))
        .arg(handle_switch("control", control))
        .arg(handle_switch("network", network))
        .current_dir(&profile)
        .env_clear()
        .envs(environment(&temporary))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(diagnostics(&profile)?);
    BrowserChild::spawn(&mut command, &[control.as_handle(), network.as_handle()])
}

fn profile_switch(profile: &Path) -> String {
    format!("--user-data-dir={}", profile.display())
}

fn handle_switch(name: &str, pipe: &File) -> String {
    format!(
        "--cm-browser-{name}-handle={}",
        pipe.as_raw_handle() as usize
    )
}

/// The kept variables, with temporary files inside the profile and only system folders on PATH.
fn environment(temporary: &Path) -> Vec<(OsString, OsString)> {
    #[allow(clippy::disallowed_methods)] // Copies named system locations, never configuration.
    let inherited = std::env::vars_os();
    environment_from(inherited, temporary, &SystemLocations::asked())
}

/// Locations Windows itself reports. The daemon runs with few variables, and without these
/// Windows code in the core expands `%SystemDrive%\ProgramData\…` to a relative path: run as an
/// administrator, the core then writes Windows' caches into its own installation folder, whose
/// check refuses anything it doesn't list.
#[derive(Default)]
struct SystemLocations {
    drive: Option<OsString>,
    program_data: Option<OsString>,
}

impl SystemLocations {
    fn asked() -> Self {
        Self {
            drive: cm_platform::system_drive().ok().map(OsString::from),
            program_data: cm_platform::program_data_dir()
                .ok()
                .map(|folder| folder.into_os_string()),
        }
    }
}

fn environment_from(
    inherited: impl Iterator<Item = (OsString, OsString)>,
    temporary: &Path,
    locations: &SystemLocations,
) -> Vec<(OsString, OsString)> {
    let is_named = |name: &OsStr, wanted: &str| name.eq_ignore_ascii_case(wanted);
    let mut values = Vec::new();
    let mut system_root = None;
    for (name, value) in inherited {
        if is_named(&name, "SystemRoot") {
            system_root = Some(value.clone());
            values.push((name, value));
        } else if KEPT_ENVIRONMENT.iter().any(|kept| is_named(&name, kept)) {
            values.push((name, value));
        }
    }
    for (name, value) in [
        ("SystemDrive", &locations.drive),
        ("ProgramData", &locations.program_data),
        ("ALLUSERSPROFILE", &locations.program_data),
    ] {
        if let Some(value) = value
            && !values.iter().any(|(kept, _)| is_named(kept, name))
        {
            values.push((name.into(), value.clone()));
        }
    }
    for name in ["TEMP", "TMP"] {
        values.push((name.into(), temporary.as_os_str().to_os_string()));
    }
    if let Some(root) = system_root {
        let root = Path::new(&root);
        let mut path = root.join("System32").into_os_string();
        path.push(";");
        path.push(root);
        values.push(("PATH".into(), path));
    }
    values
}

/// Chromium's error output, kept only by tests: a product build has nowhere to show it.
fn diagnostics(_profile: &Path) -> io::Result<Stdio> {
    #[cfg(test)]
    return Ok(File::options()
        .append(true)
        .create(true)
        .open(_profile.join("cm-diagnostic-stderr.log"))?
        .into());
    #[cfg(not(test))]
    Ok(Stdio::null())
}

/// The main process; its job holds everything it starts and closes with it.
pub(super) struct BrowserChild {
    pid: u32,
    child: StdMutex<Child>,
}

impl BrowserChild {
    fn spawn(command: &mut Command, inherited: &[BorrowedHandle<'_>]) -> io::Result<Self> {
        let child = cm_platform::spawn_std_child_with_handles(command, inherited)?;
        Ok(Self {
            pid: child.id(),
            child: StdMutex::new(child),
        })
    }

    pub(super) fn id(&self) -> u32 {
        self.pid
    }

    /// The SID of the account the core runs as.
    pub(super) fn user(&self) -> io::Result<String> {
        let child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        super::profile_tokens::process_user(child.as_handle())
    }

    pub(super) fn try_wait(&self) -> io::Result<Option<std::process::ExitStatus>> {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_wait()
    }

    pub(super) fn terminate(&self) {
        cm_platform::terminate_child_job(self.pid);
    }
}

impl Drop for BrowserChild {
    fn drop(&mut self) {
        if !matches!(self.try_wait(), Ok(Some(_))) {
            self.terminate();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use tokio::net::windows::named_pipe::NamedPipeServer;
    use tokio::time::timeout;

    use super::*;

    /// A process that stays alive long enough to prove something else ended it.
    fn lasting_child() -> BrowserChild {
        let system = cm_platform::command_prompt().unwrap();
        let mut command = Command::new(system.with_file_name("ping.exe"));
        command
            .args(["-n", "120", "127.0.0.1"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        BrowserChild::spawn(&mut command, &[]).unwrap()
    }

    async fn wait_until_gone(pid: u32) {
        timeout(Duration::from_secs(10), async {
            while cm_platform::ProcessIdentity::of(pid).unwrap().is_some() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("the process must end");
    }

    #[tokio::test]
    async fn dropping_a_running_child_ends_its_process() {
        let child = lasting_child();
        let pid = child.pid;
        assert!(matches!(child.try_wait(), Ok(None)));
        assert!(cm_platform::ProcessIdentity::of(pid).unwrap().is_some());
        drop(child);
        wait_until_gone(pid).await;
    }

    #[tokio::test]
    async fn dropping_a_finished_child_changes_nothing() {
        let child = lasting_child();
        let pid = child.pid;
        child.terminate();
        timeout(Duration::from_secs(10), async {
            while child.try_wait().unwrap().is_none() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        drop(child);
        wait_until_gone(pid).await;
    }

    fn fake_core(root: &Path) -> Arc<Bundle> {
        Arc::new(super::super::bundle::tests::write_valid_core(root))
    }

    async fn pipes() -> (NamedPipeServer, File, NamedPipeServer, File) {
        let (control, control_child) = cm_platform::private_pipe().await.unwrap();
        let (network, network_child) = cm_platform::private_pipe().await.unwrap();
        (control, control_child, network, network_child)
    }

    #[tokio::test]
    async fn a_start_abandoned_before_it_runs_changes_nothing() {
        let core = tempfile::tempdir().unwrap();
        let bundle = fake_core(core.path());
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("browser");
        let (_control, control_child, _network, network_child) = pipes().await;
        let abandoned = Arc::new(AtomicBool::new(false));
        drop(Abandoned(Arc::clone(&abandoned)));
        let refused = prepare_and_start(
            &abandoned,
            &bundle,
            &profile,
            &control_child,
            &network_child,
            Preparation::CreateProfile,
        );
        assert_eq!(refused.err().unwrap().kind(), io::ErrorKind::Interrupted);
        assert!(!profile.exists());
    }

    #[tokio::test]
    async fn a_maintenance_start_never_creates_the_profile() {
        let core = tempfile::tempdir().unwrap();
        let bundle = fake_core(core.path());
        let root = tempfile::tempdir().unwrap();
        let profile = root.path().join("browser");
        let (_control, control_child, _network, network_child) = pipes().await;
        let refused = start_detached(
            bundle,
            profile.clone(),
            control_child,
            network_child,
            Preparation::ExistingCopy,
        )
        .await;
        assert_eq!(refused.err().unwrap().kind(), io::ErrorKind::NotFound);
        assert!(!profile.exists());
    }

    #[test]
    fn the_core_is_told_a_plain_profile_path() {
        let verbatim = Path::new(r"\\?\C:\Users\someone\browser");
        assert_eq!(
            profile_switch(&cm_platform::without_verbatim_prefix(verbatim)),
            r"--user-data-dir=C:\Users\someone\browser"
        );
    }

    #[test]
    fn fills_in_the_system_locations_the_daemon_was_started_without() {
        let locations = SystemLocations {
            drive: Some("C:".into()),
            program_data: Some(r"C:\ProgramData".into()),
        };
        let value = |values: &[(OsString, OsString)], wanted: &str| {
            let found: Vec<_> = values
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case(wanted))
                .map(|(_, value)| value.to_str().unwrap().to_owned())
                .collect();
            assert!(found.len() <= 1, "{wanted} twice");
            found.into_iter().next()
        };
        let bare = [
            ("SystemRoot", r"C:\Windows"),
            ("USERPROFILE", r"C:\Users\someone"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let values = environment_from(bare.into_iter(), Path::new(r"C:\p\tmp"), &locations);
        assert_eq!(value(&values, "SystemDrive").unwrap(), "C:");
        assert_eq!(value(&values, "ProgramData").unwrap(), r"C:\ProgramData");
        assert_eq!(
            value(&values, "ALLUSERSPROFILE").unwrap(),
            r"C:\ProgramData"
        );

        let full = [("SYSTEMDRIVE", "D:"), ("PROGRAMDATA", r"D:\Data")]
            .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let values = environment_from(full.into_iter(), Path::new(r"C:\p\tmp"), &locations);
        assert_eq!(value(&values, "SystemDrive").unwrap(), "D:");
        assert_eq!(value(&values, "ProgramData").unwrap(), r"D:\Data");
        assert_eq!(
            value(&values, "ALLUSERSPROFILE").unwrap(),
            r"C:\ProgramData"
        );

        let unknown = environment_from(
            std::iter::empty(),
            Path::new(r"C:\p\tmp"),
            &SystemLocations::default(),
        );
        assert_eq!(value(&unknown, "SystemDrive"), None);
    }

    #[test]
    fn passes_only_named_system_locations_and_a_private_temporary_folder() {
        let inherited = [
            ("SystemRoot", r"C:\Windows"),
            ("USERPROFILE", r"C:\Users\someone"),
            ("Path", r"C:\evil;C:\Windows"),
            ("TEMP", r"C:\shared"),
            ("API_KEY", "secret"),
            ("https_proxy", "http://direct"),
        ]
        .map(|(name, value)| (OsString::from(name), OsString::from(value)));
        let values = environment_from(
            inherited.into_iter(),
            Path::new(r"C:\profile\tmp"),
            &SystemLocations::default(),
        );
        let value = |wanted: &str| {
            values
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
                .map(|(_, value)| value.to_str().unwrap().to_owned())
        };
        assert_eq!(value("SystemRoot").unwrap(), r"C:\Windows");
        assert_eq!(value("USERPROFILE").unwrap(), r"C:\Users\someone");
        assert_eq!(value("TEMP").unwrap(), r"C:\profile\tmp");
        assert_eq!(value("TMP").unwrap(), r"C:\profile\tmp");
        assert_eq!(value("PATH").unwrap(), r"C:\Windows\System32;C:\Windows");
        assert_eq!(value("API_KEY"), None);
        assert_eq!(value("https_proxy"), None);
        assert_eq!(
            values
                .iter()
                .filter(|(name, _)| name.eq_ignore_ascii_case("PATH"))
                .count(),
            1
        );
    }
}
