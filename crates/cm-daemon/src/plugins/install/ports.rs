//! What installing needs from the rest of the daemon, as traits so every flow can be tested with
//! stand-ins: the store client, the processes plugins run in, the compiler that gets a component
//! ready for this computer, and what the sandbox keeps of a plugin.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::{ApiError, PluginBlock, PluginGrantEnd, PluginKind, PluginLogLine, PublisherTier};
use tokio::sync::watch;

use crate::app_store::{AppStore, PackageDocument, StorePackage};
use crate::auth::signed::Signed;
use crate::plugins::SignedFile;
use crate::plugins::account::AccountText;
use crate::plugins::process::plugin_host;
use crate::plugins::windows::FloatingPage;

/// The store as installing uses it.
#[async_trait]
pub(crate) trait Store: Send + Sync {
    /// Waits until the store is open to whoever is signed in, which it may never be.
    async fn opened(&self);
    /// The signed package of `slug`, its signature checked: the current version, or the newest
    /// build of `version`.
    async fn package(&self, slug: &str, version: Option<&str>) -> Result<StorePackage, ApiError>;
    /// Downloads the package's zip into `folder` and checks it against the signed size and
    /// hash; answers the file.
    async fn download(
        &self,
        package: &StorePackage,
        folder: &Path,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<PathBuf, ApiError>;
    /// Checks a kept envelope again.
    fn verify(&self, envelope: &Signed) -> Result<PackageDocument, ApiError>;
    fn blocked(&self, plugin: &str, version: &str) -> Option<PluginBlock>;
    /// As [`Self::blocked`], by the slug the store lists, for plugins loaded from folders.
    fn blocked_slug(&self, slug: &str, version: &str) -> Option<PluginBlock>;
    fn blocklist_changes(&self) -> watch::Receiver<u64>;
    fn report_installed(&self, slug: &str, version: &str);
    fn report_removed(&self, slug: &str);
}

#[async_trait]
impl Store for AppStore {
    async fn opened(&self) {
        AppStore::opened(self).await;
    }

    async fn package(&self, slug: &str, version: Option<&str>) -> Result<StorePackage, ApiError> {
        AppStore::package(self, slug, version).await
    }

    async fn download(
        &self,
        package: &StorePackage,
        folder: &Path,
        progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<PathBuf, ApiError> {
        AppStore::download(self, package, folder, progress).await
    }

    fn verify(&self, envelope: &Signed) -> Result<PackageDocument, ApiError> {
        AppStore::verify(self, envelope)
    }

    fn blocked(&self, plugin: &str, version: &str) -> Option<PluginBlock> {
        AppStore::blocked(self, plugin, version)
    }

    fn blocked_slug(&self, slug: &str, version: &str) -> Option<PluginBlock> {
        AppStore::blocked_slug(self, slug, version)
    }

    fn blocklist_changes(&self) -> watch::Receiver<u64> {
        AppStore::blocklist_changes(self)
    }

    fn report_installed(&self, slug: &str, version: &str) {
        AppStore::report_installed(self, slug, version);
    }

    fn report_removed(&self, slug: &str) {
        AppStore::report_removed(self, slug);
    }
}

/// One plugin to run, as its signed document and manifest say (`crate::plugins::PluginSpec`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Launch {
    /// Its id in the store.
    pub(crate) id: String,
    pub(crate) slug: String,
    /// As its manifest names it, which the app shows its notifications under.
    pub(crate) name: String,
    pub(crate) names: BTreeMap<String, String>,
    pub(crate) version: String,
    pub(crate) program: Program,
    pub(crate) kind: PluginKind,
    pub(crate) tier: PublisherTier,
    /// As the signed document lists them, with the implied ones (`storage` always, `network`
    /// with hosts, `ui` with pages).
    pub(crate) permissions: Vec<String>,
    /// The hosts it may connect to.
    pub(crate) domains: Vec<String>,
    /// For an account-level plugin, the accounts it is attached to.
    pub(crate) accounts: Vec<InstanceId>,
    /// `plugins/<id>/data/`.
    pub(crate) data: PathBuf,
    /// The ids of its pages.
    pub(crate) pages: Vec<String>,
    /// Those of them that float, when it may have any.
    pub(crate) floating: Vec<FloatingPage>,
    /// An account-level plugin's skills, commands and agents, checked.
    pub(crate) account_text: Option<Arc<AccountText>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Program {
    /// A component compiled for this computer, which the plugin host runs.
    Wasm { component: PathBuf },
    /// An official native plugin's own program, and what its signed document says of the file.
    Native {
        executable: PathBuf,
        signed: SignedFile,
    },
}

/// How a plugin's process is doing (`crate::plugins::PluginStatus`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunStatus {
    pub(crate) state: RunState,
    /// Failures in a row; ten minutes of running without one start the count again.
    pub(crate) failures: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RunState {
    Starting,
    Running,
    /// Waiting to start again after a failure.
    Waiting,
    /// It failed too often and stays stopped until it is started again.
    Failed(String),
    Stopped,
}

/// Where plugins run (`crate::plugins::Plugins`).
#[async_trait]
pub(crate) trait Runner: Send + Sync {
    /// Starts `launch` in place of whatever runs for its id, and answers once the plugin says
    /// it started. After an error it is still started again with backoff until stopped.
    async fn start(&self, launch: Launch) -> Result<(), String>;
    /// Stops it, and it stays stopped; the session it may have been granted ends for `why`.
    async fn stop(&self, id: &str, why: PluginGrantEnd);
    /// Nobody is signed in any more: whoever was let in to this computer is cut off at once,
    /// whatever each plugin is busy with.
    fn sign_out(&self);
    fn status(&self, id: &str) -> Option<RunStatus>;
    /// Hears every change of its status, while it is known.
    fn watch(&self, id: &str) -> Option<watch::Receiver<RunStatus>>;
    /// Whether a session it hosts is open: asked for, allowed or in use. Stopping or updating
    /// it ends that session.
    fn hosts_session(&self, id: &str) -> bool;
    /// Moves whenever a session opens or ends.
    fn session_changes(&self) -> watch::Receiver<u64>;
    /// Whether a conversation it opened, and still has, is at work: starting, answering or
    /// waiting for the person's answer. Stopping or updating it ends that conversation.
    fn has_busy_conversation(&self, id: &str) -> bool;
    /// Its newest log lines, oldest first.
    fn log(&self, id: &str, lines: usize) -> Vec<PluginLogLine>;
}

/// Gets a component ready to run on this computer.
#[async_trait]
pub(crate) trait Compiler: Send + Sync {
    async fn precompile(&self, wasm: &Path, out: &Path) -> Result<(), String>;
}

/// What the operating system's sandbox keeps of a plugin between runs: on Windows its
/// AppContainer profile, which goes once the plugin's data is deleted for good.
#[async_trait]
pub(crate) trait Sandboxes: Send + Sync {
    async fn delete(&self, slug: &str) -> Result<(), String>;
}

/// The longest a component may take to compile.
const COMPILE_TIMEOUT: Duration = Duration::from_secs(300);
/// The longest deleting a plugin's sandbox may take.
const DELETE_TIMEOUT: Duration = Duration::from_secs(60);
/// The most of the compiler's complaint kept for the log.
const MAX_COMPLAINT: usize = 2000;

/// `cm-plugin-host precompile <plugin.wasm> <out.cwasm>`, with the plugin host beside the
/// running daemon.
#[derive(Debug, Clone, Default)]
pub(crate) struct HostCompiler {
    /// Another program, for tests.
    pub(crate) program: Option<PathBuf>,
}

impl HostCompiler {
    fn program(&self) -> Option<PathBuf> {
        match &self.program {
            Some(program) => Some(program.clone()),
            None => plugin_host().ok(),
        }
    }
}

#[async_trait]
impl Compiler for HostCompiler {
    async fn precompile(&self, wasm: &Path, out: &Path) -> Result<(), String> {
        let program = self
            .program()
            .ok_or_else(|| "the plugin host is not installed".to_owned())?;
        let mut command = tokio::process::Command::new(program);
        command
            .arg("precompile")
            .arg(wasm)
            .arg(out)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let child = cm_platform::spawn_child(&mut command)
            .map_err(|error| format!("could not start the plugin host: {error}"))?;
        let output = tokio::time::timeout(COMPILE_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| "compiling took too long".to_owned())?
            .map_err(|error| format!("the plugin host failed: {error}"))?;
        if output.status.success() && out.is_file() {
            return Ok(());
        }
        let complaint = String::from_utf8_lossy(&output.stderr);
        let complaint: String = complaint.trim().chars().take(MAX_COMPLAINT).collect();
        Err(format!("compiling failed ({}): {complaint}", output.status))
    }
}

/// `cm-plugin-host delete-sandbox --plugin <slug>`, with the plugin host beside the running
/// daemon. Only Windows keeps anything, so elsewhere nothing runs.
#[derive(Debug, Clone, Default)]
pub(crate) struct HostSandboxes {
    /// Another program, run on every system, for tests.
    pub(crate) program: Option<PathBuf>,
}

#[async_trait]
impl Sandboxes for HostSandboxes {
    async fn delete(&self, slug: &str) -> Result<(), String> {
        let program = match &self.program {
            Some(program) => program.clone(),
            None if cfg!(windows) => {
                plugin_host().map_err(|_| "the plugin host is not installed".to_owned())?
            }
            None => return Ok(()),
        };
        let mut command = tokio::process::Command::new(program);
        command
            .arg("delete-sandbox")
            .arg("--plugin")
            .arg(slug)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        let child = cm_platform::spawn_child(&mut command)
            .map_err(|error| format!("could not start the plugin host: {error}"))?;
        let output = tokio::time::timeout(DELETE_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| "deleting the sandbox took too long".to_owned())?
            .map_err(|error| format!("the plugin host failed: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let complaint = String::from_utf8_lossy(&output.stderr);
        let complaint: String = complaint.trim().chars().take(MAX_COMPLAINT).collect();
        Err(format!(
            "deleting the sandbox failed ({}): {complaint}",
            output.status
        ))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn script(folder: &Path, name: &str, body: &str) -> PathBuf {
        let path = folder.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("written");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).expect("runnable");
        path
    }

    #[tokio::test]
    async fn the_plugin_host_deletes_a_sandbox_by_the_plugins_slug() {
        let folder = tempfile::tempdir().unwrap();
        let said = folder.path().join("said");
        let host = HostSandboxes {
            program: Some(script(
                folder.path(),
                "host.sh",
                &format!("echo \"$@\" > '{}'", said.display()),
            )),
        };
        host.delete("weather-helper").await.expect("deleted");
        assert_eq!(
            std::fs::read_to_string(&said).unwrap(),
            "delete-sandbox --plugin weather-helper\n"
        );

        let refusing = HostSandboxes {
            program: Some(script(
                folder.path(),
                "refusing.sh",
                "echo 'access denied' >&2; exit 1",
            )),
        };
        let error = refusing.delete("weather-helper").await.expect_err("failed");
        assert!(error.contains("access denied"), "{error}");
    }

    #[tokio::test]
    async fn only_windows_keeps_anything_to_delete() {
        HostSandboxes::default()
            .delete("weather-helper")
            .await
            .expect("nothing runs");
    }
}
