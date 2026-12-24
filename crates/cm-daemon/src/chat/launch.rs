//! What the daemon starts a conversation's programs with: only the CLI's public flags
//! (`--plugin-dir`, `--settings`, `--session-id`, `--resume`, `--fork-session`,
//! `--permission-mode` or `--dangerously-skip-permissions`, `--model`, `--effort`,
//! `--worktree`). A test holds them to what the app's own engine, taken out in 0.1.56, made of
//! the same choices (`tests/chat/fixtures/launch.json`).

use std::collections::BTreeMap;
use std::sync::Arc;

use cm_chat::wire::{BridgeCommand, EncodeError, MAX_PLUGIN_DIRS, Ready};
use cm_proto::chat::PermissionModeId;
use cm_proto::{Program, TerminalEnv, is_effort_word};
use secrecy::SecretString;

use super::guest::{BRIDGE_LOADER, plugin_files};
use super::runner::config::{LaunchChoice, LaunchStart, OwnedLaunch, WorktreeBase, WorktreeLaunch};
use crate::plugins::account::AccountText;

const MAX_WORKTREE_NAME_CHARS: usize = 64;
/// How long `init` may be: the bridge reads at most 8 MiB of it.
const MAX_INIT_BYTES: usize = 6 * 1024 * 1024;

/// `isModelName`: an alias or a full id, never anything read as more.
pub(crate) fn is_model_name(model: &str) -> bool {
    let mut bytes = model.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && model.len() <= 100
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"._:[]-".contains(&byte))
}

/// `nameProblem` is none: a name `--worktree` takes.
pub(crate) fn is_worktree_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    let is_shaped = bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.len() <= MAX_WORKTREE_NAME_CHARS
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte));
    is_shaped && !name.contains("..") && !name.ends_with('.') && !name.ends_with(".lock")
}

/// `launchArgs`.
fn mode_args(mode: Option<PermissionModeId>) -> Vec<String> {
    let mode = match mode {
        Some(PermissionModeId::Bypass) => return vec!["--dangerously-skip-permissions".into()],
        Some(PermissionModeId::Default) => "default",
        Some(PermissionModeId::AcceptEdits) => "acceptEdits",
        Some(PermissionModeId::Plan) => "plan",
        Some(PermissionModeId::Auto) => "auto",
        Some(PermissionModeId::DontAsk) => "dontAsk",
        Some(PermissionModeId::Unknown) | None => return Vec::new(),
    };
    vec!["--permission-mode".into(), mode.into()]
}

/// `resumeArgs`.
pub(crate) fn resume_args(start: &LaunchStart) -> Vec<String> {
    match start {
        LaunchStart::New { session } => vec!["--session-id".into(), session.clone()],
        LaunchStart::Resume { session } => vec!["--resume".into(), session.clone()],
        LaunchStart::Fork { session } => {
            vec!["--resume".into(), session.clone(), "--fork-session".into()]
        }
    }
}

/// `worktreeArgs`: last, so a missing name cannot take another argument for one.
fn worktree_args(worktree: Option<&WorktreeLaunch>) -> Vec<String> {
    match worktree {
        None => Vec::new(),
        Some(WorktreeLaunch {
            name: Some(name), ..
        }) if is_worktree_name(name) => vec!["--worktree".into(), name.clone()],
        Some(_) => vec!["--worktree".into()],
    }
}

/// `--settings` for this launch alone, as `JSON.stringify` writes the app's object: the keys in
/// its order. The daemon's own launch with full access also names the mode Claude Code falls back to
/// when the account's organization disables full access (`fallback`; never one of the app's).
fn settings(
    mode: Option<PermissionModeId>,
    worktree: Option<&WorktreeLaunch>,
    rendezvous: &str,
    fallback: Option<PermissionModeId>,
) -> String {
    let mut fields = Vec::new();
    if mode == Some(PermissionModeId::Bypass) {
        fields.push(r#""skipDangerousModePermissionPrompt":true"#.to_owned());
        if let Some(word) = fallback.and_then(settings_mode) {
            fields.push(format!(r#""permissions":{{"defaultMode":"{word}"}}"#));
        }
    }
    if let Some(worktree) = worktree.filter(|worktree| worktree.sets_base) {
        let base = match worktree.base {
            WorktreeBase::Fresh => "fresh",
            WorktreeBase::Head => "head",
        };
        fields.push(format!(r#""worktree":{{"baseRef":"{base}"}}"#));
    }
    let rendezvous = serde_json::Value::String(rendezvous.to_owned());
    fields.push(format!(r#""env":{{"CM_RENDEZVOUS":{rendezvous}}}"#));
    format!("{{{}}}", fields.join(","))
}

/// A mode as `permissions.defaultMode` names it; none for full access or one not known.
fn settings_mode(mode: PermissionModeId) -> Option<&'static str> {
    match mode {
        PermissionModeId::Default => Some("default"),
        PermissionModeId::AcceptEdits => Some("acceptEdits"),
        PermissionModeId::Plan => Some("plan"),
        PermissionModeId::Auto => Some("auto"),
        PermissionModeId::DontAsk => Some("dontAsk"),
        PermissionModeId::Bypass | PermissionModeId::Unknown => None,
    }
}

/// `claudeArgs`.
fn launch_args(
    ready: &Ready,
    choice: &LaunchChoice,
    fallback: Option<PermissionModeId>,
) -> Vec<String> {
    if let Some(plugin) = &choice.plugin {
        return super::plugin_tier::args(
            ready.plugin_dir.as_deref(),
            &ready.rendezvous,
            plugin,
            choice.mode,
        );
    }
    let mut args = Vec::new();
    if let Some(folder) = &ready.plugin_dir {
        args.extend(["--plugin-dir".to_owned(), folder.clone()]);
    }
    for folder in &ready.plugin_dirs {
        args.extend(["--plugin-dir".to_owned(), folder.clone()]);
    }
    args.push("--settings".into());
    args.push(settings(
        choice.mode,
        choice.worktree.as_ref(),
        &ready.rendezvous,
        fallback,
    ));
    if let Some(model) = choice.model.as_deref().filter(|model| is_model_name(model)) {
        args.extend(["--model".to_owned(), model.to_owned()]);
    }
    if let Some(level) = choice
        .effort
        .as_deref()
        .filter(|level| is_effort_word(level))
    {
        args.extend(["--effort".to_owned(), level.to_owned()]);
    }
    args.extend(mode_args(choice.mode));
    args
}

/// `claude`'s arguments once the bridge said `ready` (`onReady`). A new conversation the CLI
/// wrote already (`claimed`) is taken up, and a resumed session finds its worktree by itself.
/// `fallback`: the daemon's own [`OwnedLaunch::fallback_mode`].
pub(crate) fn claude_args(
    ready: &Ready,
    start: &LaunchStart,
    choice: &LaunchChoice,
    fallback: Option<PermissionModeId>,
) -> Vec<String> {
    let mut args = launch_args(ready, choice, fallback);
    match start {
        LaunchStart::New { session } if ready.claimed => {
            args.extend(resume_args(&LaunchStart::Resume {
                session: session.clone(),
            }));
        }
        _ => {
            args.extend(resume_args(start));
            if choice.plugin.is_none() {
                args.extend(worktree_args(choice.worktree.as_ref()));
            }
        }
    }
    args
}

/// What the `claude` of a conversation the daemon runs gets first: its instructions. Its server
/// goes in the session's MCP configuration (`SessionRequest::lead_tools`, `task_tools`), never
/// on the command line, which would show its token.
pub(crate) fn owned_args(owned: &OwnedLaunch) -> Vec<String> {
    vec![
        "--append-system-prompt".to_owned(),
        owned.instructions.clone(),
    ]
}

/// The session the bridge's `ready` says `claude` takes up, as `onReady`'s `taken`.
pub(crate) fn taken(ready: &Ready, start: &LaunchStart) -> LaunchStart {
    match start {
        LaunchStart::New { session } if ready.claimed => LaunchStart::Resume {
            session: session.clone(),
        },
        other => other.clone(),
    }
}

/// The bridge's `init`: the plugin's token (made by the daemon, never logged), the bridge's own
/// session name, the plugin's files, the conversation to `claim`, and the skills, commands and
/// agents of the account's plugins, as many as the line has room for.
pub(crate) fn init_line(
    token: SecretString,
    session: String,
    claim: Option<&str>,
    account_text: &[Arc<AccountText>],
) -> Result<String, EncodeError> {
    let mut init = BridgeCommand::Init {
        token,
        session,
        files: plugin_files(),
        claim: claim.map(str::to_owned),
        account_plugins: Vec::new(),
    };
    let room = MAX_INIT_BYTES.saturating_sub(init.encode()?.len());
    if let BridgeCommand::Init {
        account_plugins, ..
    } = &mut init
    {
        *account_plugins = fitting(account_text, room);
    }
    init.encode()
}

/// The files of the account's plugins, in order, as many as fit in `room` bytes of `init`.
fn fitting(account_text: &[Arc<AccountText>], mut room: usize) -> Vec<BTreeMap<String, String>> {
    let mut fitting = Vec::new();
    for text in account_text {
        let size = serde_json::to_string(text.files()).map_or(usize::MAX, |json| json.len() + 1);
        if fitting.len() == MAX_PLUGIN_DIRS || size > room {
            tracing::warn!(plugin = %text.slug(), "a plugin's skills, commands and agents did not fit in a conversation's start, which goes on without them");
            continue;
        }
        room -= size;
        fitting.push(text.files().clone());
    }
    fitting
}

/// The bridge's program: the loader, which reads the program off its input.
pub(crate) fn bridge_program() -> Program {
    Program::Shell {
        argv: Some(
            ["python3", "-I", "-c", BRIDGE_LOADER]
                .into_iter()
                .map(str::to_owned)
                .collect(),
        ),
    }
}

/// The environment the app gives a chat tab's `claude` (`terminalRegistry.ts`).
pub(crate) fn claude_env(app_version: &str) -> TerminalEnv {
    TerminalEnv {
        colorterm: Some("truecolor".into()),
        term_program: Some("ClaudeManager".into()),
        term_program_version: Some(app_version.to_owned()),
        ..TerminalEnv::default()
    }
}

/// Random lower-case hex, as the app's `randomHex(bytes)`.
pub(crate) fn random_hex(bytes: usize) -> String {
    let mut random = vec![0u8; bytes];
    getrandom::fill(&mut random).expect("the system has randomness");
    random.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
#[path = "launch_tests.rs"]
mod tests;
