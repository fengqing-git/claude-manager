mod blocked;
mod bundle;
mod console_reset;
mod local_tools;
mod local_tools_pending;
mod local_tools_protocol;
mod protocol;
mod proxy;
mod sharing;
#[cfg(target_os = "macos")]
mod verified;

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use cm_model::{Folder, InstanceId};
use cm_proto::McpTransport;
use tokio_util::sync::CancellationToken;

use super::discovery::{Discovered, Scope};
use super::host_process::Launch;
use super::login_env::Environment;
use super::spec::{Secrets, Spec};
use crate::daemon::Daemon;

pub(super) const ID: &str = "builtin:chrome-devtools";
pub(super) const NAME: &str = "cm-chrome-devtools";
pub(super) const ALLOW_RULE: &str = "mcp__cm-chrome-devtools";

pub(super) struct Service {
    instances: PathBuf,
    daemon: OnceLock<Weak<Daemon>>,
    connections: Mutex<Connections>,
}

#[derive(Default)]
struct Connections {
    next: u64,
    epochs: HashMap<InstanceId, u64>,
    open: HashMap<u64, (InstanceId, CancellationToken)>,
    grants: HashMap<InstanceId, Vec<Folder>>,
}

impl Connections {
    fn stop(&mut self, instance: InstanceId) {
        let epoch = self.epochs.entry(instance).or_default();
        *epoch = epoch.saturating_add(1);
        self.grants.remove(&instance);
        for (account, cancel) in self.open.values() {
            if *account == instance {
                cancel.cancel();
            }
        }
    }
}

pub(super) struct Connected {
    service: Arc<Service>,
    id: u64,
}

impl Drop for Connected {
    fn drop(&mut self) {
        self.service
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .open
            .remove(&self.id);
    }
}

impl Service {
    pub(super) fn new(instances: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            instances,
            daemon: OnceLock::new(),
            connections: Mutex::default(),
        })
    }

    pub(super) fn bind(&self, daemon: Weak<Daemon>) {
        let _ = self.daemon.set(daemon);
    }

    pub(super) fn epoch(&self, instance: InstanceId) -> u64 {
        self.connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .epochs
            .get(&instance)
            .copied()
            .unwrap_or(0)
    }

    pub(super) fn connected(
        self: &Arc<Self>,
        instance: InstanceId,
        epoch: u64,
        cancel: CancellationToken,
    ) -> Option<Connected> {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if connections.epochs.get(&instance).copied().unwrap_or(0) != epoch {
            return None;
        }
        connections.next = connections.next.checked_add(1)?;
        let id = connections.next;
        connections.open.insert(id, (instance, cancel));
        Some(Connected {
            service: Arc::clone(self),
            id,
        })
    }

    pub(super) fn stop(&self, instance: InstanceId) {
        let mut connections = self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        connections.stop(instance);
    }

    pub(super) fn discovered(&self) -> Discovered {
        let root = bundle::root().unwrap_or_else(|_| PathBuf::from("mcp/chrome-devtools"));
        let node = root.join(if cfg!(windows) { "node.exe" } else { "node" });
        let entry = root.join("cm-entry.mjs");
        let command = node.to_string_lossy().into_owned();
        let args = vec![entry.to_string_lossy().into_owned()];
        let installed = node.is_file() && entry.is_file() && root.join("manifest.json").is_file();
        Discovered {
            id: ID.into(),
            name: NAME.into(),
            scope: Scope::BuiltIn,
            spec: if installed {
                Ok(Spec::Stdio {
                    command: command.clone(),
                    args: args.clone(),
                    env: Secrets::default(),
                })
            } else {
                Err("the built-in Chrome DevTools components are not installed".into())
            },
            view: McpTransport::Stdio {
                command,
                args,
                env_names: Vec::new(),
            },
        }
    }

    pub(super) fn launch(
        &self,
        instance: InstanceId,
        shared: &[Folder],
        inherited: &Environment,
    ) -> io::Result<(Launch, Vec<Folder>)> {
        let daemon = self
            .daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(daemon_stopping)?;
        let shared = sharing::permitted(shared, &daemon.folder_rules());
        let bundle = bundle::Bundle::installed()?;
        self.launch_bundle(instance, &shared, inherited, bundle)
    }

    fn launch_bundle(
        &self,
        instance: InstanceId,
        shared: &[Folder],
        inherited: &Environment,
        bundle: bundle::Bundle,
    ) -> io::Result<(Launch, Vec<Folder>)> {
        let state = self.instances.join(instance.to_string()).join("devtools");
        cm_platform::create_private_dir(&state).map_err(io::Error::other)?;
        let temporary = state.join("tmp");
        let artifacts = state.join("artifacts");
        cm_platform::create_private_dir(&temporary).map_err(io::Error::other)?;
        cm_platform::create_private_dir(&artifacts).map_err(io::Error::other)?;
        let state = permission_path(&state.canonicalize()?)?;
        let mut roots = Vec::new();
        let shared = sharing::checked(shared);
        for folder in &shared {
            roots.push(permission_path(Path::new(&folder.path))?);
        }
        let mut args = vec!["--experimental-permission".into()];
        for path in [&bundle.root, &state].into_iter().chain(roots.iter()) {
            let path = permission_path(path)?;
            args.push(format!("--allow-fs-read={}", path.display()));
        }
        args.push(format!("--allow-fs-write={}", state.display()));
        args.extend([
            bundle.entry.to_string_lossy().into_owned(),
            "--state-dir".into(),
            state.to_string_lossy().into_owned(),
            "--roots-json".into(),
            serde_json::to_string(&roots)?,
        ]);
        let mut env = Vec::new();
        for name in ["SystemRoot", "WINDIR", "SystemDrive", "COMSPEC", "PATHEXT"] {
            if let Some(value) = inherited.get(name) {
                env.push((name.into(), value.into()));
            }
        }
        env.extend([
            ("HOME".into(), state.to_string_lossy().into_owned()),
            ("USERPROFILE".into(), state.to_string_lossy().into_owned()),
            ("TMPDIR".into(), temporary.to_string_lossy().into_owned()),
            ("TEMP".into(), temporary.to_string_lossy().into_owned()),
            ("TMP".into(), temporary.to_string_lossy().into_owned()),
            ("LANG".into(), "en_US.UTF-8".into()),
            ("CHROME_DEVTOOLS_MCP_NO_USAGE_STATISTICS".into(), "1".into()),
            ("CHROME_DEVTOOLS_MCP_NO_UPDATE_CHECKS".into(), "1".into()),
        ]);
        self.record_grants(instance, &shared);
        Ok((
            Launch {
                program: bundle.node,
                args,
                env,
                cwd: state,
                server: ID.into(),
                is_host_control: false,
            },
            shared,
        ))
    }

    async fn browser(
        &self,
        instance: InstanceId,
    ) -> io::Result<crate::browser::devtools::Connection> {
        let daemon = self
            .daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(daemon_stopping)?;
        let status = crate::handlers::browser::ensure_for_tools(&daemon, instance)
            .await
            .map_err(io::Error::other)?;
        if status.state != cm_proto::BrowserState::Running {
            return Err(io::Error::other("the account browser is unavailable"));
        }
        daemon.browsers.devtools(instance).await
    }
}

fn daemon_stopping() -> io::Error {
    io::Error::new(io::ErrorKind::BrokenPipe, "Claude Manager is stopping")
}

fn permission_path(path: &Path) -> io::Result<PathBuf> {
    let path = cm_platform::without_verbatim_prefix(path);
    if !path.is_absolute()
        || path
            .to_str()
            .is_none_or(|text| text.contains([',', '*', '?', '\n', '\r', '\0']))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported filesystem permission path",
        ));
    }
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported filesystem permission path",
        ));
    }
    Ok(path)
}

pub(super) use proxy::{Access, serve};

#[cfg(test)]
mod tests;

#[cfg(test)]
mod runtime_tests;

#[cfg(test)]
pub(super) mod fixture;
