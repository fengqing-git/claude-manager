//! Starting a plugin's program: the plugin host for WebAssembly plugins, the program itself
//! for native ones; its standard streams carry the channel and its log, and nothing else of the
//! daemon reaches it.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use cm_platform::ProcessIdentity;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::{Child, Command};

use super::grant::Tier;
use super::{PluginSpec, Program, SignedFile};

const PLUGIN_HOST: &str = if cfg!(windows) {
    "cm-plugin-host.exe"
} else {
    "cm-plugin-host"
};

/// What a plugin's program keeps of the daemon's environment. The plugin host hands `LOCALAPPDATA`
/// on to its sandboxed copy, which Windows 10 does not start without it.
const KEPT_ENVIRONMENT: &[&str] = if cfg!(windows) {
    &[
        "LOCALAPPDATA",
        "SystemRoot",
        "SystemDrive",
        "windir",
        "TEMP",
        "TMP",
    ]
} else {
    &["TMPDIR"]
};

/// A started program and its standard streams.
pub(crate) struct Launched {
    pub(crate) pid: Option<u32>,
    pub(crate) output: Box<dyn AsyncRead + Send + Unpin>,
    pub(crate) input: Box<dyn AsyncWrite + Send + Unpin>,
    pub(crate) errors: Option<Box<dyn AsyncRead + Send + Unpin>>,
    pub(crate) process: Box<dyn Process>,
}

#[async_trait]
pub(crate) trait Process: Send {
    /// Waits for the program to end; says how it did.
    async fn wait(&mut self) -> String;
    async fn kill(&mut self);

    /// The process as the system knows it, for reading what it costs and telling its connections
    /// from others' (`grants`); pretend programs may have none.
    fn identity(&self) -> Option<ProcessIdentity> {
        None
    }
}

#[derive(Debug, Error)]
pub(crate) enum LaunchError {
    /// Something changed it since it was installed, so trying again is of no use.
    #[error("it is not the file the store signed")]
    Altered,
    #[error(transparent)]
    Io(#[from] io::Error),
}

#[async_trait]
pub(crate) trait Launch: Send + Sync {
    async fn launch(&self, spec: &PluginSpec) -> Result<Launched, LaunchError>;
}

/// Most mebibytes of memory the plugin host lets a plugin of `tier` use; `None` for no limit.
fn memory_mib(tier: Tier) -> Option<u32> {
    match tier {
        Tier::Regular => Some(256),
        Tier::Partner => Some(512),
        Tier::Official => None,
    }
}

/// The plugin host's own limit on keeping the processor without yielding (`BUSY_LIMIT` in
/// cm-plugin-host), which [`command`] leaves as it is.
const HOST_BUSY_LIMIT_MS: u64 = 30_000;

/// What the plugin host holds a plugin to; a program of its own has neither limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) memory_bytes: Option<u64>,
    pub(crate) busy_ms: Option<u64>,
}

pub(crate) fn limits(spec: &PluginSpec) -> Limits {
    match spec.program {
        Program::Wasm { .. } => Limits {
            memory_bytes: memory_mib(spec.grant.tier()).map(|mib| u64::from(mib) << 20),
            busy_ms: Some(HOST_BUSY_LIMIT_MS),
        },
        Program::Native { .. } => Limits::default(),
    }
}

/// `cm-plugin-host` next to the running daemon, when it is there.
pub(super) fn plugin_host() -> io::Result<PathBuf> {
    let program = std::env::current_exe()?
        .parent()
        .map(|folder| folder.join(PLUGIN_HOST))
        .filter(|program| program.is_file());
    program.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "cm-plugin-host is missing"))
}

fn folder_of(path: &Path) -> io::Result<&Path> {
    path.parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "the program has no folder"))
}

/// The command that runs `spec`, with `host` as the plugin host.
pub(crate) fn command(spec: &PluginSpec, host: &Path) -> io::Result<Command> {
    let mut command = match &spec.program {
        Program::Wasm { component } => {
            let mut command = Command::new(host);
            command
                .arg("run")
                .arg("--plugin")
                .arg(&spec.slug)
                .arg("--version")
                .arg(&spec.version)
                .arg("--component")
                .arg(component);
            if let Some(mib) = memory_mib(spec.grant.tier()) {
                command.arg("--memory-mib").arg(mib.to_string());
            }
            command.current_dir(folder_of(component)?);
            command
        }
        Program::Native { executable, .. } => {
            let mut command = Command::new(executable);
            command.current_dir(folder_of(executable)?);
            command
        }
    };
    command.env_clear();
    for name in KEPT_ENVIRONMENT {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    Ok(command)
}

/// Programs started for real.
pub(crate) struct Programs;

/// Fails unless the program is still the one that was installed.
async fn check(executable: &Path, signed: &SignedFile) -> Result<(), LaunchError> {
    let (executable, signed) = (executable.to_owned(), signed.clone());
    let is_signed = tokio::task::spawn_blocking(move || signed.is_at(&executable))
        .await
        .map_err(io::Error::other)??;
    if is_signed {
        Ok(())
    } else {
        Err(LaunchError::Altered)
    }
}

#[async_trait]
impl Launch for Programs {
    async fn launch(&self, spec: &PluginSpec) -> Result<Launched, LaunchError> {
        let host = match &spec.program {
            Program::Wasm { .. } => plugin_host()?,
            Program::Native { executable, signed } => {
                check(executable, signed).await?;
                PathBuf::new()
            }
        };
        let mut child = cm_platform::spawn_child(&mut command(spec, &host)?)?;
        // Readings check it, so they are never of a later program given the same pid.
        let identity = child.id().and_then(identify);
        let missing = || io::Error::other("the program's standard streams are missing");
        let output = child.stdout.take().ok_or_else(missing)?;
        let input = child.stdin.take().ok_or_else(missing)?;
        let errors = child.stderr.take();
        Ok(Launched {
            pid: child.id(),
            output: Box::new(output),
            input: Box::new(input),
            errors: errors.map(|errors| Box::new(errors) as Box<dyn AsyncRead + Send + Unpin>),
            process: Box::new(Running { child, identity }),
        })
    }
}

fn identify(pid: u32) -> Option<ProcessIdentity> {
    ProcessIdentity::of(pid).unwrap_or_else(|error| {
        tracing::debug!(%error, pid, "a plugin's process could not be identified");
        None
    })
}

struct Running {
    child: Child,
    identity: Option<ProcessIdentity>,
}

#[async_trait]
impl Process for Running {
    async fn wait(&mut self) -> String {
        match self.child.wait().await {
            Ok(status) => format!("the program ended ({status})"),
            Err(error) => format!("the program could not be waited for: {error}"),
        }
    }

    async fn kill(&mut self) {
        if let Err(error) = self.child.kill().await {
            tracing::warn!(%error, "a plugin's program could not be ended");
        }
    }

    fn identity(&self) -> Option<ProcessIdentity> {
        self.identity.clone()
    }
}

#[cfg(test)]
mod tests {
    use cm_plugin_channel::exports::AttachKind;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::plugins::grant::Grant;

    fn spec(program: Program, tier: Tier) -> PluginSpec {
        PluginSpec {
            id: "0193e4f2-0000-7000-8000-000000000001".into(),
            slug: "weather-helper".into(),
            name: "Weather helper".into(),
            names: Default::default(),
            version: "1.2.0".into(),
            program,
            grant: Grant::new(AttachKind::App, tier, &[], &[], Vec::new()).unwrap(),
            data: PathBuf::from("/data"),
            pages: Vec::new(),
            floating: Vec::new(),
            account_text: None,
        }
    }

    fn native(executable: impl Into<PathBuf>, bytes: &[u8]) -> Program {
        Program::Native {
            executable: executable.into(),
            signed: SignedFile::of(bytes),
        }
    }

    fn arguments(command: &Command) -> Vec<String> {
        command
            .as_std()
            .get_args()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn webassembly_plugins_run_in_the_plugin_host() {
        let component = PathBuf::from("/plugins/a/1.2.0/plugin.cwasm");
        let regular = command(
            &spec(
                Program::Wasm {
                    component: component.clone(),
                },
                Tier::Regular,
            ),
            Path::new("/app/cm-plugin-host"),
        )
        .unwrap();
        assert_eq!(regular.as_std().get_program(), "/app/cm-plugin-host");
        assert_eq!(
            arguments(&regular),
            [
                "run",
                "--plugin",
                "weather-helper",
                "--version",
                "1.2.0",
                "--component",
                "/plugins/a/1.2.0/plugin.cwasm",
                "--memory-mib",
                "256"
            ]
        );
        assert_eq!(
            regular.as_std().get_current_dir(),
            Some(Path::new("/plugins/a/1.2.0"))
        );
        let official = command(
            &spec(Program::Wasm { component }, Tier::Official),
            Path::new("/app/cm-plugin-host"),
        )
        .unwrap();
        assert!(!arguments(&official).contains(&"--memory-mib".to_owned()));
    }

    #[test]
    fn the_plugin_host_holds_webassembly_plugins_to_its_limits() {
        let wasm = |tier| {
            let component = PathBuf::from("/plugins/a/1.2.0/plugin.cwasm");
            limits(&spec(Program::Wasm { component }, tier))
        };
        assert_eq!(
            wasm(Tier::Regular),
            Limits {
                memory_bytes: Some(256 << 20),
                busy_ms: Some(30_000)
            }
        );
        assert_eq!(wasm(Tier::Partner).memory_bytes, Some(512 << 20));
        assert_eq!(
            wasm(Tier::Official),
            Limits {
                memory_bytes: None,
                busy_ms: Some(30_000)
            }
        );
        assert_eq!(
            limits(&spec(native("/plugins/b/helper", b""), Tier::Official)),
            Limits::default()
        );
    }

    #[test]
    fn native_plugins_run_alone_with_little_of_the_environment() {
        let program = native("/plugins/b/bin/aarch64-apple-darwin/helper", b"");
        let native = command(&spec(program, Tier::Official), Path::new("/unused")).unwrap();
        assert_eq!(arguments(&native), Vec::<String>::new());
        assert_eq!(
            native.as_std().get_current_dir(),
            Some(Path::new("/plugins/b/bin/aarch64-apple-darwin"))
        );
        let kept: Vec<String> = native
            .as_std()
            .get_envs()
            .filter(|(_, value)| value.is_some())
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect();
        assert!(
            kept.iter()
                .all(|name| KEPT_ENVIRONMENT.contains(&name.as_str()))
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_native_program_starts_only_as_the_store_signed_it() {
        use std::os::unix::fs::PermissionsExt;

        const SIGNED: &[u8] = b"#!/bin/sh\nexit 7\n";
        let folder = tempfile::tempdir().unwrap();
        let executable = folder.path().join("helper");
        std::fs::write(&executable, SIGNED).unwrap();
        std::fs::set_permissions(&executable, PermissionsExt::from_mode(0o700)).unwrap();
        let spec = spec(native(&executable, SIGNED), Tier::Official);
        let mut started = Programs.launch(&spec).await.unwrap();
        let ended = started.process.wait().await;
        assert!(ended.contains('7'), "{ended}");

        // Replaced since, by one that would run just as well.
        std::fs::write(&executable, b"#!/bin/sh\nexit 8\n").unwrap();
        let altered = Programs.launch(&spec).await.err();
        assert!(matches!(altered, Some(LaunchError::Altered)), "{altered:?}");
        std::fs::remove_file(&executable).unwrap();
        let missing = Programs.launch(&spec).await.err();
        assert!(matches!(missing, Some(LaunchError::Io(_))), "{missing:?}");
    }
}
