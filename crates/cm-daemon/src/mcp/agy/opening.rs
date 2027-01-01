//! What a conversation with agy has before a program of its own starts: a name by which the app's
//! tools know it, the servers that only its folder brings, and the word whether agy goes by the
//! app's plugin there. How long one waits for that, and what becomes of one that does not get it,
//! is as with Claude Code (`crate::mcp::session`).

use std::collections::BTreeSet;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use cm_instance::AgyPlugin;
use cm_model::InstanceId;
use serde_json::Value;

use super::spelling;
use crate::chat::runners::OwnServer;
use crate::instance::InstanceHandle;
use crate::mcp::catalog::Place;
use crate::mcp::session::{NoTools, Steps, TOO_LONG, Tries};
use crate::mcp::{AccountBridge, McpHost, SessionTools, project_folder};

/// A conversation that a program of agy's is about to start for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Opening<'a> {
    pub(crate) account: InstanceId,
    /// The id of the chat host it runs in, with which the program is started.
    pub(crate) host: &'a str,
    /// By agy's id for it, or the daemon's stand-in.
    pub(crate) session: &'a str,
    /// The folder it works in, on this computer.
    pub(crate) folder: &'a Path,
    /// The same, as Linux names it.
    pub(crate) cwd: &'a str,
    /// The crew's tools of one the daemon runs itself, for the run it is in now.
    pub(crate) own: Option<&'a OwnServer>,
}

/// What the program starts with.
#[derive(Default, Clone, PartialEq)]
pub(crate) struct Given {
    /// `mcpServers`, as ACP spells them. agy gives a tool of theirs up after three minutes; the
    /// plugin's have as long as they need.
    pub(crate) servers: Vec<Value>,
    /// agy goes without the app's plugin: its tools are not there, nor is what keeps a
    /// conversation that plans from changing files.
    pub(crate) is_plugin_off: bool,
    /// It has none of this computer's servers: they did not get ready in time.
    pub(crate) lacks_tools: bool,
}

impl fmt::Debug for Given {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // There are keys in some.
        let servers: Vec<_> = self.servers.iter().map(|one| &one["name"]).collect();
        formatter
            .debug_struct("Given")
            .field("servers", &servers)
            .field("is_plugin_off", &self.is_plugin_off)
            .field("lacks_tools", &self.lacks_tools)
            .finish()
    }
}

/// Gives conversations with agy the app's tools.
#[async_trait]
pub(crate) trait ConversationTools: Send + Sync {
    /// Asked before each program, once the account's agy is ready. A person's begins without what
    /// does not get ready in time, and says so; one of the crew's is not opened then, nor where
    /// agy goes without the plugin.
    async fn given(&self, opening: Opening<'_>) -> Result<Given, NoTools>;

    /// agy named the conversation that went by `stand_in`.
    fn named(&self, account: InstanceId, stand_in: &str, session: &str);
}

/// An account whose Linux runs, as far as its tools are concerned.
#[async_trait]
pub(crate) trait Tooled: Send + Sync {
    /// None where nothing of this computer can be reached.
    fn bridge(&self) -> Option<Arc<AccountBridge>>;
    /// How the app's plugin stands for a conversation that works in `folder`.
    async fn plugin(&self, folder: &str) -> Result<AgyPlugin, String>;
}

#[async_trait]
impl Tooled for InstanceHandle {
    fn bridge(&self) -> Option<Arc<AccountBridge>> {
        self.account()?.mcp_bridge()
    }

    async fn plugin(&self, folder: &str) -> Result<AgyPlugin, String> {
        let account = self.account().ok_or("the account has no Linux here")?;
        let plugin = account.agy_plugin(folder).await;
        plugin.map_err(|error| format!("cannot look at the plugin: {}", error.code))
    }
}

type Accounts = Box<dyn Fn(InstanceId) -> Option<Arc<dyn Tooled>> + Send + Sync>;

/// Gives the conversations of every account their tools.
pub(crate) struct Tools {
    mcp: Arc<McpHost>,
    accounts: Accounts,
}

impl Tools {
    pub(crate) fn new(mcp: Arc<McpHost>, accounts: Accounts) -> Self {
        Self { mcp, accounts }
    }

    /// The servers of the folder. `plugin` says how that stands as soon as it is known: it matters
    /// also where nothing else gets ready.
    async fn look(
        &self,
        account: &dyn Tooled,
        opening: &Opening<'_>,
        steps: &mut Steps,
        plugin: &mut Option<AgyPlugin>,
    ) -> Result<Vec<Value>, String> {
        steps.next("plugin");
        *plugin = Some(account.plugin(opening.cwd).await?);
        let Some(bridge) = account.bridge() else {
            return Ok(Vec::new());
        };
        steps.next("hub");
        // Nothing reaches a server without it, the plugin's neither.
        bridge.until_hub_runs().await;
        steps.next("folder");
        self.mcp.servers_of_folder(&bridge, opening).await
    }
}

#[async_trait]
impl ConversationTools for Tools {
    async fn given(&self, opening: Opening<'_>) -> Result<Given, NoTools> {
        let (instance, session) = (opening.account, opening.session);
        let known = self.mcp.conversations();
        if !known.begins(instance, opening.host, session, opening.own) {
            tracing::warn!(%instance, session, host = opening.host, "the tools of a conversation with agy will not know it");
        }
        // The account is gone: its relay does not open either.
        let Some(account) = (self.accounts)(instance) else {
            return Ok(Given::default());
        };
        let is_crews = opening.own.is_some();
        let mut tries = Tries::new(is_crews);
        loop {
            let limit = tries.begin();
            let (mut steps, mut plugin) = (Steps::default(), None);
            let looking = self.look(&*account, &opening, &mut steps, &mut plugin);
            let found = tokio::time::timeout_at(limit, looking)
                .await
                .unwrap_or_else(|_| Err(TOO_LONG.to_owned()));
            steps.end();
            let count = tries.count;
            // Nor is it on where nobody can tell.
            let is_plugin_off = plugin != Some(AgyPlugin::On);
            match found {
                // It may be about to be written.
                Ok(_) if plugin == Some(AgyPlugin::Missing) => {
                    tracing::warn!(%instance, session, is_crews, tries = count, %steps, "the app's plugin of agy is not there");
                }
                Ok(servers) => {
                    let of_folder = servers.len();
                    tracing::info!(%instance, session, ?plugin, of_folder, tries = count, %steps, "gave a conversation with agy its tools");
                    if is_crews && is_plugin_off {
                        return Err(NoTools);
                    }
                    return Ok(Given {
                        servers,
                        is_plugin_off,
                        lacks_tools: false,
                    });
                }
                Err(reason) => {
                    tracing::warn!(%instance, session, is_crews, tries = count, %steps, reason, "could not get the tools of a conversation with agy ready");
                }
            }
            if !tries.go_on().await {
                let waited_s = tries.waited_s();
                tracing::warn!(%instance, session, is_crews, waited_s, "gave up on the tools of a conversation with agy");
                return if is_crews {
                    Err(NoTools)
                } else {
                    Ok(Given {
                        is_plugin_off,
                        lacks_tools: true,
                        ..Given::default()
                    })
                };
            }
        }
    }

    fn named(&self, account: InstanceId, stand_in: &str, session: &str) {
        self.mcp.conversations().named(account, stand_in, session);
    }
}

impl McpHost {
    /// The servers that the folder brings which a conversation works in, beside the plugin's.
    async fn servers_of_folder(
        &self,
        bridge: &AccountBridge,
        opening: &Opening<'_>,
    ) -> Result<Vec<Value>, String> {
        let loaded = self.load(true).await;
        let loaded =
            loaded.map_err(|error| format!("cannot read the MCP settings: {}", error.code))?;
        let folder = opening.folder.to_owned();
        let project = tokio::task::spawn_blocking(move || project_folder(&folder))
            .await
            .map_err(|_| "cannot look at the conversation's folder".to_owned())?;
        let place = Place {
            cwd: opening.folder,
            project: &project,
        };
        let (none, tools) = (BTreeSet::new(), SessionTools::default());
        let here = self
            .offer(bridge, &loaded, Some(place), &none, tools)
            .await
            .entries;
        let everywhere = self
            .offer(bridge, &loaded, None, &none, tools)
            .await
            .entries;
        let is_own = |(name, entry): &(&String, &Value)| everywhere.get(*name) != Some(entry);
        let own = here.iter().filter(is_own);
        Ok(spelling::over_acp(own, opening.host))
    }
}
