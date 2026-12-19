use serde::{Deserialize, Serialize};

/// One entry of the daemon's catalog of Claude Code launch options (`claude.launchOptions`):
/// flags and environment variables an account can have added to every new `claude` session.
/// The app names each by its id and shows what it adds when it has no words for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeLaunchOption {
    /// Stable, such as `chrome`; what `Instance.claudeOptions` holds.
    pub id: String,
    /// What a session gets, such as `["--chrome"]`; may be empty when `env` is not.
    pub flags: Vec<String>,
    /// Variables the session's `claude` starts with, such as
    /// `CLAUDE_CODE_EXPERIMENTAL_CODE_MODE=1`. Ones the session sets itself stay its own.
    pub env: Vec<ClaudeLaunchVariable>,
    /// Explicit arguments that already decide what the option would; any of them in a
    /// session's own arguments keeps the option out of it.
    pub decided_by: Vec<String>,
    /// Whether `claude -p` runs (headless, including delegated tasks) get it too.
    pub is_for_print_mode: bool,
    /// Whether the app's own terminal and chat tabs get it too; `claudeN` and `cm claude` in
    /// a terminal on this computer always do.
    pub is_for_app: bool,
    /// Whether turning it on lets Claude do more without asking: the app confirms first.
    pub is_risky: bool,
    /// A Claude Code feature its makers call experimental, which may change or go away.
    pub is_experimental: bool,
}

/// An environment variable a launch option sets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeLaunchVariable {
    pub name: String,
    pub value: String,
}

/// Whether the Claude extension is installed in an account's own browser on this computer
/// (`browser.claudeExtension`): never, as no browser of an account runs there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeExtensionStatus {
    pub instance: cm_model::InstanceId,
    pub is_installed: bool,
}
