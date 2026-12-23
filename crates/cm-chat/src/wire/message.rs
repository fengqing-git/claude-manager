//! One line from the bridge, as `parseBridgeLine` in the desktop's `protocol.ts` reads it.
//! Linux is untrusted: every line is checked and bounded, and anything else is refused.

use serde::Serialize;
use serde_json::Value;

use super::command::Decision;
use super::event::BridgeEvent;
use super::event_parse::parse_event;
use super::history::{HistoryMessage, parse_history_message};
use super::suggestion::{PermissionSuggestion, parse_suggestions};
use super::values::{
    MAX_NAME_UNITS, Object, array, is_plain_path, is_true, name, one_of, plain, request_id,
    session_id, sized, text, text_or_empty, utf16_len,
};
use super::worktree::{WorktreeMessage, parse_worktree_message};

const MAX_PLUGIN_VERSION_UNITS: usize = 32;
/// `MAX_ACCOUNT_PLUGINS` in the bridge.
pub const MAX_PLUGIN_DIRS: usize = 32;
const MAX_REASON_UNITS: usize = 300;
const MAX_FILE_ENTRIES: usize = 50;
const MAX_FILE_PATH_UNITS: usize = 1024;
/// `MAX_ANSWER_LABEL` in the bridge, `MAX_ANSWER_LABEL_CHARS` in the desktop.
const MAX_ANSWER_LABEL_UNITS: usize = 2000;

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum BridgeMessage {
    Ready(Ready),
    Failed {
        reason: String,
    },
    Hello(Hello),
    Permission(PermissionRequest),
    /// Withdrawn: why, says `reason`.
    PermissionCancel {
        id: String,
        reason: CancelReason,
    },
    /// An answer came for a request that expired (`CancelReason::Expired`): the bridge did not
    /// take it, and nobody got it.
    AnswerRefused {
        id: String,
    },
    /// The bridge took an answer to a request, before anything beneath judged it; `label` is how
    /// the answer read on its card. A replay of the bridge's log keeps the card answered.
    Answered {
        id: String,
        decision: Decision,
        label: Option<String>,
    },
    /// Answered like a card, with `answer`, but by the app: the person sees nothing of it.
    AppRequest {
        id: String,
        kind: AppRequestKind,
        #[serde(skip_serializing_if = "Option::is_none")]
        input: Option<Value>,
    },
    ImageSaved {
        id: String,
        path: String,
    },
    ImageFailed {
        id: String,
        reason: String,
    },
    /// The session folder's files that match a `list_files`, best first.
    Files {
        request_id: String,
        entries: Vec<FileEntry>,
        is_partial: bool,
    },
    FilesFailed {
        request_id: String,
    },
    NotesFolder {
        request_id: String,
        path: String,
    },
    NotesFailed {
        request_id: String,
    },
    Event {
        event: BridgeEvent,
    },
    #[serde(untagged)]
    History(HistoryMessage),
    #[serde(untagged)]
    Worktree(WorktreeMessage),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    /// None when the organization seats the plugin: `claude` starts without `--plugin-dir`.
    pub plugin_dir: Option<String>,
    /// Where the bridge wrote the account-level plugins `init` gave it; none when the
    /// organization seats the plugin, whose settings would refuse them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plugin_dirs: Vec<String>,
    pub rendezvous: String,
    pub cli: Option<String>,
    pub marketplace: Option<MarketplaceState>,
    /// The CLI already wrote the conversation `init` named as `claim`: it is taken up.
    #[serde(skip_serializing_if = "is_false")]
    pub claimed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    pub protocol: f64,
    pub cli: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub session: Option<String>,
    /// The plugin's own version.
    pub plugin: Option<String>,
    pub tier: Option<PluginTier>,
    /// Whether an organization's managed settings govern the session.
    pub managed: Option<bool>,
    pub base_ref: Option<WorktreeBase>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionRequest {
    pub id: String,
    pub kind: RequestKind,
    pub tool: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<Value>,
    pub can_remember: bool,
    /// The CLI's `permission_suggestions`, a bad one `None` where it stood.
    pub suggestions: Vec<Option<PermissionSuggestion>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// Relative to the session's folder, `/` between segments; a folder's ends in `/`.
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MarketplaceState {
    Installed,
    Current,
    Repaired,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginTier {
    Prepend,
    User,
    Append,
    Builtin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorktreeBase {
    Fresh,
    Head,
}

/// Why the bridge withdrew a request (`permission_cancel`'s `reason`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CancelReason {
    /// A stop: nobody will answer it now.
    Aborted,
    /// Nobody answered it while the plugin's hook could wait, or nobody waited for its answer any
    /// more: Claude Code asks in the terminal, if it still runs.
    Expired,
    /// Handed to the CLI's own dialog: the view went to the terminal, or the bridge is ending.
    /// So is a reason this version does not know.
    Terminal,
}

/// What a card asks; `Session` is a sub-session Claude wants to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestKind {
    Permission,
    Question,
    Plan,
    Session,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AppRequestKind {
    Sessions,
    SessionMessage,
    SessionModel,
}

const MARKETPLACE_STATES: &[(&str, MarketplaceState)] = &[
    ("installed", MarketplaceState::Installed),
    ("current", MarketplaceState::Current),
    ("repaired", MarketplaceState::Repaired),
    ("unavailable", MarketplaceState::Unavailable),
];

const PLUGIN_TIERS: &[(&str, PluginTier)] = &[
    ("prepend", PluginTier::Prepend),
    ("user", PluginTier::User),
    ("append", PluginTier::Append),
    ("builtin", PluginTier::Builtin),
];

const WORKTREE_BASES: &[(&str, WorktreeBase)] =
    &[("fresh", WorktreeBase::Fresh), ("head", WorktreeBase::Head)];

const CARD_KINDS: &[(&str, RequestKind)] = &[
    ("question", RequestKind::Question),
    ("plan", RequestKind::Plan),
    ("session", RequestKind::Session),
];

const APP_REQUEST_KINDS: &[(&str, AppRequestKind)] = &[
    ("sessions", AppRequestKind::Sessions),
    ("session_message", AppRequestKind::SessionMessage),
    ("session_model", AppRequestKind::SessionModel),
];

const DECISIONS: &[(&str, Decision)] = &[
    ("allow", Decision::Allow),
    ("allow_session", Decision::AllowSession),
    ("deny", Decision::Deny),
    ("terminal", Decision::Terminal),
];

fn parse_ready(raw: &Object) -> Option<BridgeMessage> {
    // Only JSON null says the organization seats the plugin: a missing directory is a bad line.
    let plugin_dir = match raw.get("pluginDir") {
        Some(Value::Null) => None,
        dir => Some(name(dir)?),
    };
    Some(BridgeMessage::Ready(Ready {
        plugin_dir,
        plugin_dirs: folders(raw.get("pluginDirs")),
        rendezvous: name(raw.get("rendezvous"))?,
        cli: name(raw.get("cli")),
        marketplace: one_of(raw.get("marketplace"), MARKETPLACE_STATES),
        claimed: is_true(raw.get("claimed")),
    }))
}

/// The folders of account-level plugins: absolute paths, at most [`MAX_PLUGIN_DIRS`]; anything
/// else said of them is left out.
fn folders(raw: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(folders)) = raw else {
        return Vec::new();
    };
    folders
        .iter()
        .filter_map(|folder| plain(Some(folder), MAX_NAME_UNITS))
        .filter(|folder| folder.starts_with('/'))
        .take(MAX_PLUGIN_DIRS)
        .collect()
}

fn parse_hello(raw: &Object) -> Option<BridgeMessage> {
    Some(BridgeMessage::Hello(Hello {
        protocol: raw.get("protocol")?.as_f64()?,
        cli: name(raw.get("cli"))?,
        model: name(raw.get("model")),
        effort: name(raw.get("effort")),
        session: session_id(raw.get("session")),
        plugin: sized(raw.get("plugin"), MAX_PLUGIN_VERSION_UNITS),
        tier: one_of(raw.get("tier"), PLUGIN_TIERS),
        managed: raw.get("managed").and_then(Value::as_bool),
        base_ref: one_of(raw.get("baseRef"), WORKTREE_BASES),
    }))
}

fn parse_permission(raw: &Object) -> Option<BridgeMessage> {
    let id = name(raw.get("id"))?;
    let tool = name(raw.get("tool"))?;
    let input = raw.get("input").cloned();
    if let Some(kind) = one_of(raw.get("kind"), APP_REQUEST_KINDS) {
        return Some(BridgeMessage::AppRequest { id, kind, input });
    }
    let kind = one_of(raw.get("kind"), CARD_KINDS).unwrap_or(RequestKind::Permission);
    let suggestions = if kind == RequestKind::Permission {
        parse_suggestions(raw.get("suggestions"))
    } else {
        Vec::new()
    };
    Some(BridgeMessage::Permission(PermissionRequest {
        id,
        kind,
        tool,
        input,
        can_remember: is_true(raw.get("canRemember")),
        suggestions,
    }))
}

/// A listed path: relative, `/` between segments, no `.` or `..`, and a folder's ends in `/`.
fn parse_file_entry(raw: &Value) -> Option<FileEntry> {
    let raw = raw.as_object()?;
    let path = raw.get("path")?.as_str()?;
    let is_dir = raw.get("isDir")?.as_bool()?;
    if path.is_empty() || utf16_len(path) > MAX_FILE_PATH_UNITS || path.starts_with('/') {
        return None;
    }
    if path.chars().any(char::is_control) || path.ends_with('/') != is_dir {
        return None;
    }
    let body = if is_dir {
        &path[..path.len() - 1]
    } else {
        path
    };
    let is_sound = body
        .split('/')
        .all(|segment| !segment.is_empty() && segment != "." && segment != "..");
    is_sound.then(|| FileEntry {
        path: path.to_owned(),
        is_dir,
    })
}

/// A message other than an event, by its `type`.
pub(crate) fn parse_message(raw: &Object) -> Option<BridgeMessage> {
    let kind = raw.get("type").and_then(Value::as_str).unwrap_or_default();
    match kind {
        "ready" => parse_ready(raw),
        "failed" => Some(BridgeMessage::Failed {
            reason: text_or_empty(raw.get("reason"), MAX_REASON_UNITS),
        }),
        "hello" => parse_hello(raw),
        "permission" => parse_permission(raw),
        "image_saved" => Some(BridgeMessage::ImageSaved {
            id: name(raw.get("id"))?,
            path: name(raw.get("path")).filter(|path| is_plain_path(path))?,
        }),
        "image_failed" => Some(BridgeMessage::ImageFailed {
            id: name(raw.get("id"))?,
            reason: text_or_empty(raw.get("reason"), MAX_REASON_UNITS),
        }),
        "permission_cancel" => Some(BridgeMessage::PermissionCancel {
            id: name(raw.get("id"))?,
            reason: match raw.get("reason").and_then(Value::as_str) {
                Some("aborted") => CancelReason::Aborted,
                Some("expired") => CancelReason::Expired,
                _ => CancelReason::Terminal,
            },
        }),
        "answer_refused" => Some(BridgeMessage::AnswerRefused {
            id: name(raw.get("id"))?,
        }),
        "answered" => Some(BridgeMessage::Answered {
            id: name(raw.get("id"))?,
            decision: one_of(raw.get("decision"), DECISIONS)?,
            label: text(raw.get("label"), MAX_ANSWER_LABEL_UNITS).filter(|label| !label.is_empty()),
        }),
        "files" => Some(BridgeMessage::Files {
            request_id: request_id(raw.get("requestId"))?,
            entries: array(raw.get("entries"))?
                .iter()
                .take(MAX_FILE_ENTRIES)
                .filter_map(parse_file_entry)
                .collect(),
            is_partial: is_true(raw.get("isPartial")),
        }),
        "files_failed" => Some(BridgeMessage::FilesFailed {
            request_id: request_id(raw.get("requestId"))?,
        }),
        "notes_folder" => {
            let request_id = request_id(raw.get("requestId"))?;
            let path = name(raw.get("path"))
                .filter(|path| is_plain_path(path) && !path.split('/').any(|part| part == ".."));
            // A path the app would not name to Claude is no folder: whoever asked hears so at once.
            Some(match path {
                Some(path) => BridgeMessage::NotesFolder { request_id, path },
                None => BridgeMessage::NotesFailed { request_id },
            })
        }
        "notes_failed" => Some(BridgeMessage::NotesFailed {
            request_id: request_id(raw.get("requestId"))?,
        }),
        "event" => Some(BridgeMessage::Event {
            event: parse_event(raw.get("event"))?,
        }),
        _ => parse_history_message(raw)
            .map(BridgeMessage::History)
            .or_else(|| parse_worktree_message(raw).map(BridgeMessage::Worktree)),
    }
}
