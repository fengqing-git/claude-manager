//! The app's own plugin of agy: a folder of ours among the person's
//! (`~/.gemini/config/plugins/claude-manager`) with the servers of our tools and of the account's
//! settings, the hook that keeps builds and plan mode in their place (`crate::builds::agy`), and
//! what agy is told of this Linux. The person's own `mcp_config.json`, `hooks.json` and
//! `GEMINI.md` are never touched.
//!
//! - It is written whole whenever it is to be another one, and never half (`plugin.py`). A copy of
//!   an account goes without it, as addresses and keys can be in it; so the app writes it anew.
//! - `agy plugin disable claude-manager` turns it off, and it stays so: nobody turns it on again
//!   for the person. A project can leave it out too. [`AgyPlugin`] says how it stands.
//! - agy names a plugin's servers `<plugin>_<server>`: `claude-manager_host`.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use cm_guest::{ExitStatus, GuestClient, RunOpts};
use cm_model::BuildPlace;
use serde_json::{Map, Value, json};

use super::{files, ready};
use crate::builds::agy::{agy_hooks, agy_told};
use crate::error::{InstanceError, Result, chain, excerpt};
use crate::runtime::Inner;

/// The plugin's name and its folder's.
pub const PLUGIN_NAME: &str = "claude-manager";

const TIMEOUT: Duration = Duration::from_secs(60);
/// A conversation waits for this, and before it for a plugin that is being written.
const LOOK_TIMEOUT: Duration = Duration::from_secs(10);
const WRITTEN_LIMIT: Duration = Duration::from_secs(20);
/// How `plugin.py` ends when something else is in the folder's place.
const IN_THE_WAY: ExitStatus = ExitStatus::Code(73);
/// Longer ones agy lists, but without a tool.
const MAX_SERVER_CHARS: usize = 32;

/// What of the plugin is up to the rest of the app.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct AgyTools {
    /// `mcpServers`, by the names of [`server_name`].
    pub servers: Map<String, Value>,
    /// The tools that need no asking in the app's conversations, as Claude's rules name them
    /// (`mcp__host`).
    pub approved: Vec<String>,
}

/// Addresses and headers can have keys in them.
impl std::fmt::Debug for AgyTools {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&String> = self.servers.keys().collect();
        formatter
            .debug_struct("AgyTools")
            .field("servers", &names)
            .field("approved", &self.approved)
            .finish()
    }
}

/// How the plugin stands for a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgyPlugin {
    On,
    /// The person turned it off (`agy plugin disable`).
    Off,
    /// The project the conversation works in leaves it out, or has another one of its name.
    Hidden,
    /// It is not there, or something else is in its place.
    Missing,
}

/// The name under which agy takes a server called `name`, but for the plugin's own before it; none
/// where nothing of `name` is left.
pub fn server_name(name: &str) -> Option<String> {
    let plain = |char: char| match char {
        'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => char,
        _ => '_',
    };
    let taken: String = name.chars().map(plain).take(MAX_SERVER_CHARS).collect();
    taken
        .contains(|char: char| char.is_ascii_alphanumeric())
        .then_some(taken)
}

/// The files of the plugin.
pub(super) fn contents(tools: &AgyTools, place: BuildPlace) -> BTreeMap<&'static str, String> {
    let text = |value: Value| format!("{value:#}\n");
    let manifest = json!({
        "name": PLUGIN_NAME,
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Claude Manager's tools and rules for this Linux. Written by the app; do not edit.",
    });
    BTreeMap::from([
        ("plugin.json", text(manifest)),
        (
            "mcp_config.json",
            text(json!({ "mcpServers": tools.servers })),
        ),
        ("hooks.json", text(agy_hooks(PLUGIN_NAME))),
        (
            "claude-manager.json",
            text(json!({ "approved": tools.approved })),
        ),
        ("rules/claude-manager.md", rule(place)),
        ("README.md", include_str!("plugin-readme.md").to_owned()),
    ])
}

/// What agy is told in every conversation, its subagents too.
fn rule(place: BuildPlace) -> String {
    let (host, told) = (host_name(), agy_told(place));
    format!(include_str!("plugin-rule.md"), host = host, builds = told)
}

const fn host_name() -> &'static str {
    if cfg!(windows) { "Windows PC" } else { "Mac" }
}

/// Has these tools in the plugin for the rest of this boot.
pub(super) async fn set_tools(inner: &Inner, tools: AgyTools) -> Result<()> {
    inner.agy.wants_tools(tools);
    put(inner).await
}

/// Writes it with what it is to hold by the time its turn comes: whoever comes last has the last
/// word on all of it.
async fn put(inner: &Inner) -> Result<()> {
    let agy = Arc::clone(&inner.agy);
    ready::in_linux(inner, async move |client, _| {
        let wanted = agy.plugin().borrow().clone();
        // It may have been taken out meanwhile.
        let tools = wanted.tools.filter(|_| *agy.wanted().borrow());
        let Some(tools) = tools else {
            return Ok(());
        };
        let written = write(&client, &contents(&tools, wanted.place)).await;
        agy.plugin_settled();
        written
    })
    .await
}

/// The account's builds run somewhere else now (`Agy::builds_run_in`): agy is told so. Before
/// anybody gave it tools in this boot there is nothing to write.
pub(crate) async fn builds_moved(inner: &Inner) {
    if inner.agy.plugin().borrow().tools.is_none() {
        return;
    }
    if let Err(error) = put(inner).await {
        let (instance, error) = (inner.spec.id, chain(&error));
        tracing::warn!(%instance, %error, "cannot tell agy where builds run now");
    }
}

async fn write(client: &GuestClient, files: &BTreeMap<&'static str, String>) -> Result<()> {
    let options = RunOpts {
        timeout: TIMEOUT,
        ..RunOpts::default()
    };
    let script = super::script("plugin", &[], &format!("exec {} write\n", files::PLUGIN));
    let output = client
        .run_with_input(&script, json!(files).to_string().into(), options)
        .await?;
    if output.status.is_success() {
        return Ok(());
    }
    let why = excerpt(&output.stderr_text());
    Err(InstanceError::GuestCommand {
        action: "putting agy's plugin in place",
        detail: match output.status {
            IN_THE_WAY => why,
            status => format!("{status:?}: {why}"),
        },
    })
}

/// How it stands for a conversation that works in `folder`, a path in Linux; in a boot that has
/// not written it yet, once it has.
pub(super) async fn look(inner: &Inner, folder: &str) -> Result<AgyPlugin> {
    let machine = inner.ready_machine()?;
    let mut plugin = inner.agy.plugin();
    let settled = async {
        let settled = plugin.wait_for(|plugin| plugin.is_settled);
        // One of an earlier boot does as well.
        let _ = tokio::time::timeout(WRITTEN_LIMIT, settled).await;
        Ok(())
    };
    ready::while_running(inner, &machine, settled).await?;
    let client = machine.connected_client().await?;
    let folder = cm_guest::quote(folder);
    let body = format!("exec {} look {folder}\n", files::PLUGIN);
    let script = super::script("plugin", &[], &body);
    let options = RunOpts {
        timeout: LOOK_TIMEOUT,
        ..RunOpts::default()
    };
    let work = async {
        let output = client.run(&script, options).await?;
        let said = output.stdout_text();
        match (output.status.is_success(), said.trim()) {
            (true, "on") => Ok(AgyPlugin::On),
            (true, "off") => Ok(AgyPlugin::Off),
            (true, "hidden") => Ok(AgyPlugin::Hidden),
            (true, "missing") => Ok(AgyPlugin::Missing),
            _ => Err(InstanceError::GuestCommand {
                action: "looking at agy's plugin",
                detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
            }),
        }
    };
    ready::while_running(inner, &machine, work).await
}
