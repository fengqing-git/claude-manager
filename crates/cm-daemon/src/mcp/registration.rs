//! Persistent Claude Code registration, preserving host scopes and guest-owned settings.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use bytes::Bytes;
use cm_instance::MCP_REGISTRATION;
use cm_model::InstanceId;
use serde::Deserialize;
use serde_json::{Map, json};
use zeroize::Zeroizing;

use super::catalog::{Catalog, Place};
use super::discovery::Scope;
use super::pipe::{GuestPipe, Launcher, ToGuest};
use super::{config, project_folder};

const WRITE_LIMIT: Duration = Duration::from_secs(10);
const MAX_REPLY: usize = 1024;

pub(super) fn snapshot(
    catalog: &Catalog,
    instance: InstanceId,
    shared: &[PathBuf],
    ports: &BTreeMap<String, u16>,
) -> Zeroizing<String> {
    let globals = config::entries(&catalog.globals(instance), ports);
    let folders: BTreeSet<&PathBuf> = catalog
        .offered(instance, None, shared)
        .into_iter()
        .filter_map(|server| match &server.scope {
            Scope::Local(folder) | Scope::Project(folder) => Some(folder),
            Scope::User | Scope::Manual | Scope::BuiltIn => None,
        })
        .collect();
    let mut projects = Map::new();
    for folder in folders {
        let Some(guest) = cm_instance::guest_path(folder) else {
            continue;
        };
        let project = project_folder(folder);
        let servers: Vec<_> = catalog
            .effective(
                instance,
                Place {
                    cwd: folder,
                    project: &project,
                },
                shared,
            )
            .into_iter()
            .filter(|server| matches!(server.scope, Scope::Local(_) | Scope::Project(_)))
            .collect();
        let entries = config::entries(&servers, ports);
        if !entries.is_empty() {
            projects.insert(guest, json!({"mcpServers": entries}));
        }
    }
    Zeroizing::new(json!({"version": 1, "mcpServers": globals, "projects": projects}).to_string())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Registered {
    pub(super) registered: u32,
    pub(super) conflicts: u32,
    /// How the files it read were left: unchanged, the same registration has nothing to do.
    #[serde(default)]
    pub(super) files: Option<String>,
}

pub(super) async fn apply(launcher: &dyn Launcher, snapshot: &str) -> Result<Registered, String> {
    let applying = async {
        let GuestPipe { input, mut output } =
            launcher.launch(vec![MCP_REGISTRATION.to_owned()]).await?;
        input
            .send(ToGuest::Data(Bytes::copy_from_slice(snapshot.as_bytes())))
            .await
            .map_err(|_| "the MCP registration program ended early")?;
        input
            .send(ToGuest::Eof)
            .await
            .map_err(|_| "the MCP registration program ended early")?;
        drop(input);
        let mut reply = Vec::new();
        while let Some(chunk) = output.recv().await {
            if reply.len() + chunk.len() > MAX_REPLY {
                return Err("the MCP registration program said too much".to_owned());
            }
            reply.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&reply)
            .map_err(|_| "the MCP registration program did not confirm its result".to_owned())
    };
    tokio::time::timeout(WRITE_LIMIT, applying)
        .await
        .map_err(|_| "MCP registration took too long".to_owned())?
}
