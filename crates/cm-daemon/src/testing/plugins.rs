//! A program of a test's own, run as a plugin (`docs/plugins.md`) as an installed one is.

use std::path::Path;

use cm_plugin_channel::exports::{AttachKind, TOOLS_CALL};
use serde_json::{Value, json};

use super::daemon;
use crate::plugins::{Grant, PluginSpec, Program, SignedFile, Tier};

/// The plugin's id in the store.
pub const PLUGIN: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
/// What `tests/programs/plugin.rs` says in its hello.
const SLUG: &str = "test-plugin";
const VERSION: &str = "1.0.0";
/// The page the plugin declares.
pub const PLUGIN_PAGE: &str = "main";

/// Runs the native plugin whose program is `program`, as it is now, with `permissions`, on the
/// daemon whose data folder is `data`; why it did not start. `is_official` says whether Claude
/// Manager's own developer made it. `None` without such a daemon.
pub async fn run_plugin(
    data: &Path,
    program: &Path,
    is_official: bool,
    permissions: &[&str],
) -> Option<Result<(), String>> {
    let daemon = daemon(data)?;
    let bytes = tokio::fs::read(program).await.ok()?;
    let tier = if is_official {
        Tier::Official
    } else {
        Tier::Partner
    };
    let permissions: Vec<String> = permissions.iter().map(|name| (*name).to_owned()).collect();
    let grant = Grant::new(AttachKind::App, tier, &permissions, &[], Vec::new()).ok()?;
    let spec = PluginSpec {
        id: PLUGIN.to_owned(),
        slug: SLUG.to_owned(),
        name: "Test plugin".to_owned(),
        names: Default::default(),
        version: VERSION.to_owned(),
        program: Program::Native {
            executable: program.to_owned(),
            signed: SignedFile::of(&bytes),
        },
        grant,
        data: program.parent()?.join("data"),
        pages: vec![PLUGIN_PAGE.to_owned()],
        floating: Vec::new(),
        account_text: None,
    };
    let started = daemon.plugins.start(spec).await;
    Some(started.map_err(|error| error.to_string()))
}

/// Has that plugin use its tool `name`, on the daemon whose data folder is `data`: what it
/// answers, or why it does not. `None` without such a daemon.
pub async fn use_plugin_tool(
    data: &Path,
    name: &str,
    arguments: Value,
) -> Option<Result<Value, String>> {
    let args = json!({"name": name, "arguments": arguments});
    let answer = daemon(data)?.plugins.invoke(PLUGIN, TOOLS_CALL, args).await;
    Some(answer.map_err(|error| error.to_string()))
}
