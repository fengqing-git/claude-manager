//! The local developer tools (`cm_proto::dev_tools`): developer mode's own functions, for Claude
//! Code on this computer through `cm plugins mcp` (`plugin.devTool`) and for Claude in an
//! account's conversation through `cm-plugins`. They act as the member signed in, only while
//! the store counts them as a developer and developer mode is on; turning it on takes the
//! system's verification of the person, which no tool can give. Every refusal is a sentence
//! for Claude to pass on, in an answer that says it is one.

mod answers;
mod bench;
mod folders;

use std::collections::BTreeMap;

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_proto::dev_tools::{
    DEV_PLUGIN_LOAD, DEV_PLUGIN_LOGS, DEV_PLUGIN_RELOAD, DEV_PLUGIN_START, DEV_PLUGIN_STOP,
    DEV_PLUGIN_UNLOAD, LOCAL_TOOLS,
};
use cm_proto::{
    ApiError, DevAccess, DevBuildResult, DevBuildState, DevLogs, DevPlugin, DevStatus,
    DevToolAnswer, InstalledPlugin, PluginKind, PluginUsage,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

pub(crate) use self::bench::DaemonBench;
pub(crate) use self::folders::Origin;

/// What the tools act on: developer mode and the plugins installed here.
#[async_trait]
pub(crate) trait Workbench: Send + Sync {
    /// Developer mode and the plugins loaded from folders (`plugin.devStatus`).
    fn status(&self) -> DevStatus;
    /// Developer mode is on and its plugins may run.
    fn is_on(&self) -> bool;
    /// Every installed plugin, from the store and from folders, as `plugin.list` has them.
    fn installed(&self) -> Vec<InstalledPlugin>;
    /// The accounts on this computer, by id and name.
    async fn accounts(&self) -> Vec<(InstanceId, String)>;
    async fn build(&self, folder: &str) -> Result<DevBuildResult, ApiError>;
    async fn reload(&self, id: &str) -> Result<DevBuildResult, ApiError>;
    async fn install(&self, package: &str, accounts: Vec<InstanceId>) -> Result<(), ApiError>;
    async fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), ApiError>;
    async fn remove(&self, id: &str, delete_data: bool) -> Result<(), ApiError>;
    fn logs(&self, id: &str, after: Option<u64>) -> DevLogs;
    fn usage(&self, id: &str) -> Option<PluginUsage>;
}

/// A tool's refusal: `{error: {code, message, params}}` and whatever else helps fix it.
#[derive(Debug)]
pub(crate) struct Failure {
    code: String,
    message: String,
    params: BTreeMap<String, String>,
    extra: Map<String, Value>,
}

impl Failure {
    pub(crate) fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            params: BTreeMap::new(),
            extra: Map::new(),
        }
    }

    pub(crate) fn code(&self) -> &str {
        &self.code
    }

    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    pub(crate) fn param(mut self, name: &str, value: impl std::fmt::Display) -> Self {
        self.params.insert(name.to_owned(), value.to_string());
        self
    }

    pub(crate) fn with(mut self, name: &str, value: Value) -> Self {
        self.extra.insert(name.to_owned(), value);
        self
    }

    /// What the app said, as a sentence for Claude.
    pub(crate) fn from_api(error: &ApiError) -> Self {
        let code = serde_json::to_value(error.code)
            .ok()
            .and_then(|code| code.as_str().map(str::to_owned))
            .unwrap_or_else(|| "internal".to_owned());
        Self {
            code,
            message: sentence(&error.message),
            params: error.params.clone(),
            extra: Map::new(),
        }
    }

    pub(crate) fn answer(self) -> DevToolAnswer {
        let mut data = self.extra;
        data.insert(
            "error".to_owned(),
            json!({"code": self.code, "message": self.message, "params": self.params}),
        );
        DevToolAnswer {
            data: Value::Object(data),
            is_error: true,
        }
    }
}

/// `message` with a capital and a full stop.
fn sentence(message: &str) -> String {
    let mut characters = message.trim().chars();
    let Some(first) = characters.next() else {
        return "Claude Manager could not do this.".to_owned();
    };
    let mut text: String = first.to_uppercase().chain(characters).collect();
    if !text.ends_with(['.', '!', '?']) {
        text.push('.');
    }
    text
}

/// Why nobody may use the tools now, as the store and developer mode say; `None` when they may.
pub(crate) fn refusal(access: DevAccess, is_on: bool) -> Option<Failure> {
    let failure = match access {
        DevAccess::SignedOut => Failure::new(
            "auth_required",
            "No one is signed in to Claude Manager. The person signs in to Claude Manager as a \
             developer at its store, then turns on developer mode in Claude Manager › Settings › \
             Developer.",
        ),
        DevAccess::NotDeveloper => Failure::new(
            "not_developer",
            "The member signed in to Claude Manager is not a developer at its store. They can \
             apply in Claude Manager › Settings › Developer; once approved, they turn on \
             developer mode there.",
        ),
        DevAccess::Suspended => Failure::new(
            "developer_suspended",
            "The store has suspended this developer, so developer mode can't be used for now.",
        ),
        DevAccess::Checking | DevAccess::Unknown => Failure::new(
            "unavailable",
            "Claude Manager is still asking its store whether the member signed in is a \
             developer. Try again in a moment.",
        ),
        DevAccess::Developer if !is_on => Failure::new(
            "developer_mode_off",
            "Developer mode is off in Claude Manager. The person turns it on in Claude Manager › \
             Settings › Developer: it asks the system to verify them, so only they can turn it \
             on, never Claude or a tool.",
        ),
        DevAccess::Developer => return None,
    };
    Some(failure)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Load {
    folder: String,
    #[serde(default)]
    accounts: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    plugin: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Logs {
    plugin: Option<String>,
    after: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Unload {
    plugin: String,
    #[serde(default)]
    delete_data: bool,
}

/// Answers one call of a local tool.
pub(crate) async fn call(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    name: &str,
    arguments: Value,
) -> DevToolAnswer {
    if !LOCAL_TOOLS.contains(&name) {
        return Failure::new("not_found", format!("There is no tool named {name}.")).answer();
    }
    if let Some(refused) = refusal(bench.status().access, bench.is_on()) {
        return refused.answer();
    }
    let arguments = match arguments {
        Value::Null => json!({}),
        arguments => arguments,
    };
    let outcome = match name {
        DEV_PLUGIN_LOAD => match parse::<Load>(arguments) {
            Ok(load) => self::load(bench, origin, load).await,
            Err(failure) => Err(failure),
        },
        DEV_PLUGIN_RELOAD => match parse::<Target>(arguments) {
            Ok(target) => reload(bench, origin, &target.plugin).await,
            Err(failure) => Err(failure),
        },
        DEV_PLUGIN_STOP | DEV_PLUGIN_START => match parse::<Target>(arguments) {
            Ok(target) => switch(bench, origin, &target.plugin, name == DEV_PLUGIN_START).await,
            Err(failure) => Err(failure),
        },
        DEV_PLUGIN_LOGS => match parse::<Logs>(arguments) {
            Ok(logs) => self::logs(bench, origin, logs).await,
            Err(failure) => Err(failure),
        },
        DEV_PLUGIN_UNLOAD => match parse::<Unload>(arguments) {
            Ok(unload) => self::unload(bench, origin, unload).await,
            Err(failure) => Err(failure),
        },
        _ => Err(Failure::new(
            "not_found",
            format!("There is no tool named {name}."),
        )),
    };
    match outcome {
        Ok(data) => DevToolAnswer {
            data,
            is_error: false,
        },
        Err(failure) => failure.answer(),
    }
}

fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, Failure> {
    serde_json::from_value(arguments).map_err(|error| {
        Failure::new(
            "invalid_arguments",
            format!("The arguments don't fit the tool's schema: {error}."),
        )
    })
}

async fn load(bench: &dyn Workbench, origin: &Origin<'_>, load: Load) -> Result<Value, Failure> {
    let folder = origin.folder(&load.folder).await?;
    let wanted = accounts(bench, origin, &load.accounts).await?;
    let built = bench
        .build(&folder.to_string_lossy())
        .await
        .map_err(|error| Failure::from_api(&error))?;
    settle(bench, origin, built, wanted).await
}

async fn reload(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    plugin: &str,
) -> Result<Value, Failure> {
    let loaded = folder_plugin(bench, origin, plugin)?;
    let built = bench
        .reload(&loaded.id)
        .await
        .map_err(|error| Failure::from_api(&error))?;
    settle(bench, origin, built, None).await
}

/// After a build: its problems when it failed, else the plugin installed and running.
async fn settle(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    built: DevBuildResult,
    wanted: Option<Vec<InstanceId>>,
) -> Result<Value, Failure> {
    let build = &built.build;
    if build.state != DevBuildState::Succeeded {
        return Err(answers::build_failure(origin, build));
    }
    let added = built.preview.as_ref().map(|preview| preview.added.clone());
    if let Some(preview) = &built.preview {
        let is_first = preview.replaces.is_none()
            && !bench
                .status()
                .plugins
                .iter()
                .any(|plugin| plugin.id == preview.plugin.id);
        let accounts = match (preview.plugin.kind, is_first, wanted) {
            (PluginKind::Account, true, Some(accounts)) if !accounts.is_empty() => accounts,
            (PluginKind::Account, true, _) => {
                return Err(needs_accounts(bench, &preview.plugin.slug).await);
            }
            _ => Vec::new(),
        };
        bench
            .install(&preview.plugin.package, accounts)
            .await
            .map_err(|error| Failure::from_api(&error))?;
    }
    let id = built
        .preview
        .as_ref()
        .map(|preview| preview.plugin.id.clone())
        .or_else(|| build.plugin.clone())
        .ok_or_else(|| Failure::new("internal", "The build did not say which plugin it made."))?;
    let accounts = bench.accounts().await;
    let mut answer = answers::loaded(bench, origin, &id, &accounts)
        .ok_or_else(|| Failure::new("internal", "The plugin was installed but is not listed."))?;
    if let Some(added) = added {
        answer["added"] = json!(added);
    }
    let warnings = answers::warnings(origin, &build.problems);
    if !warnings.is_empty() {
        answer["warnings"] = Value::Array(warnings);
    }
    Ok(answer)
}

/// The accounts `names` name; in a conversation, its own account when none are named.
async fn accounts(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    names: &[String],
) -> Result<Option<Vec<InstanceId>>, Failure> {
    if names.is_empty() {
        return Ok(origin.account().map(|account| vec![account]));
    }
    let known = bench.accounts().await;
    let mut chosen = Vec::new();
    for name in names {
        let found = known.iter().find(|(id, account)| {
            account.eq_ignore_ascii_case(name.trim()) || id.to_string() == name.trim()
        });
        match found {
            Some((id, _)) if !chosen.contains(id) => chosen.push(*id),
            Some(_) => {}
            None => {
                let listed: Vec<&str> = known.iter().map(|(_, name)| name.as_str()).collect();
                return Err(Failure::new(
                    "not_found",
                    format!(
                        "No Claude Manager account is named \"{name}\". The accounts are: {}.",
                        listed.join(", ")
                    ),
                )
                .with("accounts", json!(listed)));
            }
        }
    }
    Ok(Some(chosen))
}

async fn needs_accounts(bench: &dyn Workbench, slug: &str) -> Failure {
    let listed: Vec<String> = bench
        .accounts()
        .await
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    Failure::new(
        "invalid_arguments",
        format!(
            "{slug} is an account-level plugin loaded for the first time: say which accounts it \
             works with in `accounts`. The accounts are: {}.",
            listed.join(", ")
        ),
    )
    .param("field", "accounts")
    .with("accounts", json!(listed))
}

async fn switch(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    plugin: &str,
    on: bool,
) -> Result<Value, Failure> {
    let loaded = folder_plugin(bench, origin, plugin)?;
    bench
        .set_enabled(&loaded.id, on)
        .await
        .map_err(|error| Failure::from_api(&error))?;
    let accounts = bench.accounts().await;
    answers::loaded(bench, origin, &loaded.id, &accounts)
        .ok_or_else(|| Failure::new("not_found", "The plugin is no longer loaded."))
}

async fn logs(bench: &dyn Workbench, origin: &Origin<'_>, logs: Logs) -> Result<Value, Failure> {
    let accounts = bench.accounts().await;
    let Some(plugin) = logs.plugin else {
        return Ok(answers::overview(bench, origin, &accounts));
    };
    let id = any_plugin(bench, origin, &plugin)?;
    Ok(answers::log(
        &id,
        bench.logs(&id, logs.after),
        bench.usage(&id),
    ))
}

async fn unload(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    unload: Unload,
) -> Result<Value, Failure> {
    let loaded = folder_plugin(bench, origin, &unload.plugin)?;
    bench
        .remove(&loaded.id, unload.delete_data)
        .await
        .map_err(|error| Failure::from_api(&error))?;
    Ok(json!({
        "removed": {"id": loaded.id, "slug": loaded.slug, "name": loaded.name},
        "dataDeleted": unload.delete_data,
    }))
}

/// The plugin loaded from a folder that `given` names by id or slug.
fn folder_plugin(
    bench: &dyn Workbench,
    origin: &Origin<'_>,
    given: &str,
) -> Result<DevPlugin, Failure> {
    let given = given.trim();
    let plugins = bench.status().plugins;
    if let Some(found) = plugins
        .iter()
        .find(|plugin| plugin.id == given || plugin.slug == given)
    {
        return Ok(found.clone());
    }
    let loaded: Vec<Value> = plugins
        .iter()
        .map(|plugin| json!({"id": plugin.id, "slug": plugin.slug, "folder": origin.show(&plugin.folder)}))
        .collect();
    Err(Failure::new(
        "not_found",
        format!(
            "No plugin loaded from a folder has the id or slug \"{given}\". Load it with \
             dev_plugin_load first."
        ),
    )
    .with("loaded", Value::Array(loaded)))
}

/// Any installed plugin `given` names, those loaded from folders first.
fn any_plugin(bench: &dyn Workbench, origin: &Origin<'_>, given: &str) -> Result<String, Failure> {
    if let Ok(loaded) = folder_plugin(bench, origin, given) {
        return Ok(loaded.id);
    }
    let given = given.trim();
    bench
        .installed()
        .into_iter()
        .find(|plugin| plugin.id == given || plugin.slug == given)
        .map(|plugin| plugin.id)
        .ok_or_else(|| {
            Failure::new(
                "not_found",
                format!("No installed plugin has the id or slug \"{given}\"."),
            )
        })
}

#[cfg(test)]
pub(crate) mod testing;

#[cfg(test)]
mod tests;
