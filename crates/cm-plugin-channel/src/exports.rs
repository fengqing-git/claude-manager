//! What the daemon invokes of the plugin: the exports of the WIT world, named and shaped as
//! there, with the arguments by name.

use serde::{Deserialize, Serialize};

/// [`StartArgs`] → `null`. The first invoke; nothing else is invoked before it answers.
pub const LIFECYCLE_START: &str = "lifecycle.start";
/// `{}` → `null`. The plugin is about to be stopped.
pub const LIFECYCLE_STOP: &str = "lifecycle.stop";
/// [`MessageArgs`] → `null`.
pub const UI_MESSAGES_ON_MESSAGE: &str = "ui-messages.on-message";
/// `{}` → [`ToolDef`]s. Plugins attached to accounts only.
pub const TOOLS_LIST: &str = "tools.list";
/// [`ToolCallArgs`] → JSON text. Plugins attached to accounts only.
pub const TOOLS_CALL: &str = "tools.call";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartArgs {
    /// [`StartConfig`] as JSON text.
    pub config: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageArgs {
    pub page: String,
    pub json: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCallArgs {
    pub account: String,
    pub name: String,
    /// JSON text.
    pub args: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    /// A JSON Schema, as JSON text.
    pub input_schema: String,
}

/// Whether a plugin works for the whole app or for the accounts it is attached to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttachKind {
    App,
    Account,
}

/// What `lifecycle.start` tells the plugin. Later versions may add keys; plugins ignore those
/// they do not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartConfig {
    /// The plugin's slug.
    pub plugin: String,
    pub version: String,
    pub kind: AttachKind,
    /// The accounts a plugin of kind `account` is attached to, by id; empty for `app`.
    #[serde(default)]
    pub accounts: Vec<String>,
    /// What it was granted, as its manifest names them, with those every plugin has.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// The language the app shows, such as `zh-TW`.
    pub language: String,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn the_start_config_has_this_shape() {
        let config = StartConfig {
            plugin: "weather".into(),
            version: "1.2.0".into(),
            kind: AttachKind::Account,
            accounts: vec!["5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10".into()],
            permissions: vec!["accounts.read".into(), "storage".into()],
            language: "zh-TW".into(),
        };
        assert_eq!(
            serde_json::to_value(&config).unwrap(),
            json!({"plugin": "weather", "version": "1.2.0", "kind": "account",
                   "accounts": ["5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10"],
                   "permissions": ["accounts.read", "storage"], "language": "zh-TW"})
        );
        let tool = ToolDef {
            name: "forecast".into(),
            description: "The weather".into(),
            input_schema: "{}".into(),
        };
        assert_eq!(
            serde_json::to_value(&tool).unwrap(),
            json!({"name": "forecast", "description": "The weather", "inputSchema": "{}"})
        );
    }
}
