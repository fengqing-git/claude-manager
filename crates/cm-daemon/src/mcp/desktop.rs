//! What Claude Desktop in an account's Linux gets of this computer's MCP servers
//! (docs/claude-desktop.md〈內建功能〉): the decisions a Claude Code session the daemon starts
//! gets, made once as Claude Desktop opens, for no folder in particular.

use std::collections::BTreeSet;

use cm_model::InstanceId;
use cm_proto::{ApiError, McpSource, McpVmScope};

use super::catalog::Plan;
use super::{McpHost, allowed_rules, shared_folders};

/// Claude Manager's MCP servers as one account's Claude Desktop sees them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DesktopOffer {
    /// A main account with collaboration on and someone to hand tasks to.
    pub(crate) has_team: bool,
    /// An account some SSH server is authorized for.
    pub(crate) has_ssh: bool,
    /// What `--allowedTools` of a session holds (`mcp__host`, `mcp__team`, …), for servers
    /// whose name is surely theirs in every folder.
    pub(crate) allowed: Vec<&'static str>,
    /// The stdio servers the persistent registration gives Linux's `~/.claude.json`, as
    /// (name, server id) for `cm-mcp connect`, by name.
    pub(crate) registered: Vec<(String, String)>,
}

impl McpHost {
    pub(crate) async fn desktop_offer(
        &self,
        instance: InstanceId,
    ) -> Result<DesktopOffer, ApiError> {
        let loaded = self.load(true).await?;
        let shared = shared_folders(&loaded.folders, instance);
        let (native, native_user) = self.native_names(instance).await?;
        let offered = loaded.catalog.offered(instance, None, &shared);
        let globals = loaded.catalog.globals(instance);
        // In Linux, a name the account's own settings or a folder's servers also use may be
        // another server than ours, depending on the folder: those are not pre-approved.
        let surely_ours: Vec<_> = globals
            .iter()
            .copied()
            .filter(|server| {
                !native.contains(&server.name)
                    && offered
                        .iter()
                        .all(|other| other.id == server.id || other.name != server.name)
            })
            .collect();
        let has_team = self.offers_team(instance).await;
        let has_ssh = self.offers_ssh(instance).await;
        let allowed = allowed_rules(&surely_ours, has_team, has_ssh, false);
        // As `cm-mcp-sync` registers them: a name Linux's own user settings hold is theirs.
        let registered = globals
            .iter()
            .filter(|server| matches!(server.plan, Some(Plan::Run { .. })))
            .filter(|server| !native_user.contains(&server.name))
            .map(|server| (server.name.clone(), server.id.clone()))
            .collect();
        Ok(DesktopOffer {
            has_team,
            has_ssh,
            allowed,
            registered,
        })
    }

    /// The names of the servers set up in `instance`'s Linux itself, of any scope and of its
    /// user scope, as last read.
    async fn native_names(
        &self,
        instance: InstanceId,
    ) -> Result<(BTreeSet<String>, BTreeSet<String>), ApiError> {
        let mut any = BTreeSet::new();
        let mut user = BTreeSet::new();
        for server in self.vm_servers().await? {
            let McpSource::Vm {
                instance: owner,
                scope,
                ..
            } = server.source
            else {
                continue;
            };
            if owner != instance {
                continue;
            }
            if scope == McpVmScope::User {
                user.insert(server.name.clone());
            }
            any.insert(server.name);
        }
        Ok((any, user))
    }
}
