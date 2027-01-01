//! Why a conversation with Antigravity cannot begin or go on, as people read it. What `agy` or
//! git said is given only where it names what there is to mend.

use cm_chat::agy::AgyRefusal;
use cm_model::Provider;
use cm_proto::{ApiError, ErrorCode};
use serde_json::Value;

/// `sh`'s for a program that is not there, which the launcher answers with.
const NOT_INSTALLED: i64 = 127;
/// `EX_CONFIG`: the launcher does not start it with settings that cannot be read.
const SETTINGS_BROKEN: i64 = 78;
const SETTINGS: &str = "~/.gemini/antigravity-cli/settings.json";

pub(super) fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    let text = value.get(field)?.as_str();
    text.filter(|text| !text.trim().is_empty())
}

fn error(code: ErrorCode, message: &str) -> ApiError {
    ApiError::new(code, message).with_param("provider", Provider::Antigravity.name())
}

fn with_detail(error: ApiError, detail: Option<&str>) -> ApiError {
    match detail.filter(|detail| !detail.is_empty()) {
        Some(detail) => error.with_param("detail", detail),
        None => error,
    }
}

pub(super) fn failed(detail: Option<&str>) -> ApiError {
    let error = error(
        ErrorCode::ProviderFailed,
        "Antigravity did not open the conversation",
    );
    with_detail(error, detail)
}

fn settings_broken(detail: Option<&str>) -> ApiError {
    let error = error(
        ErrorCode::ProviderSettingsBroken,
        "Antigravity's settings cannot be read",
    );
    with_detail(error.with_param("file", SETTINGS), detail)
}

/// As many of its programs run as may, and none of them can make room.
pub(super) fn limit_reached(limit: u32) -> ApiError {
    error(
        ErrorCode::ChatLimitReached,
        "as many conversations run as may",
    )
    .with_param("limit", limit)
}

/// Another program has the conversation, such as the person's own in a terminal.
pub(super) fn open_in_terminal() -> ApiError {
    error(
        ErrorCode::ConversationInUse,
        "the conversation goes on in a terminal",
    )
    .with_param("place", "terminal")
}

/// Linux has no name for `folder` of this computer, such as one on the network.
pub(super) fn unseen_folder(folder: &str) -> ApiError {
    ApiError::new(ErrorCode::FolderForbidden, "Linux cannot see this folder")
        .with_param("path", folder)
}

/// Why `agy` itself did not open it.
pub(super) fn refusal(why: &AgyRefusal) -> ApiError {
    match why {
        AgyRefusal::SignedOut => error(
            ErrorCode::ProviderSignedOut,
            "nobody is signed in to Antigravity",
        ),
        AgyRefusal::Missing => error(
            ErrorCode::ProviderConversationMissing,
            "Antigravity does not have the conversation any more",
        ),
        AgyRefusal::ModeRefused(words) | AgyRefusal::Failed(words) => failed(Some(words)),
    }
}

/// Why its keeper did not start it, by the keeper's own words; `folder` is the one it was to work
/// in.
pub(super) fn not_started(said: &Value, folder: &str) -> ApiError {
    let (why, detail) = (text(said, "message"), text(said, "said"));
    match text(said, "reason") {
        Some("not_trusted") => error(
            ErrorCode::ProviderFolderNotTrusted,
            "nobody said yet that Antigravity may work in this folder",
        )
        .with_param("folder", why.unwrap_or(folder)),
        Some("settings") => settings_broken(detail),
        Some(reason @ ("worktree" | "folder")) => {
            let error = ApiError::new(
                ErrorCode::WorktreeFailed,
                "the worktree to work in could not be opened",
            );
            let why = why.unwrap_or(reason);
            with_detail(error.with_param("reason", why), detail)
        }
        _ => failed(detail.or(why)),
    }
}

/// Why the program ended before it said a word; none where that says nothing of what to mend.
pub(super) fn never_spoke(exited: &Value) -> Option<ApiError> {
    let said = text(exited, "said");
    match exited.get("code").and_then(Value::as_i64) {
        Some(NOT_INSTALLED) => {
            let words = "Antigravity is not installed yet";
            Some(with_detail(
                error(ErrorCode::ProviderNotInstalled, words),
                said,
            ))
        }
        Some(SETTINGS_BROKEN) => Some(settings_broken(said)),
        _ => said.map(|said| failed(Some(said))),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_keepers_words_become_the_apps() {
        let failed = |reason: &str, message: &str, said: Value| {
            let told = json!({ "reason": reason, "message": message, "said": said });
            not_started(&told, "/Users/me/app")
        };
        let trust = failed("not_trusted", "/Users/me/app", Value::Null);
        assert_eq!(trust.code, ErrorCode::ProviderFolderNotTrusted);
        assert_eq!(trust.param("folder"), Some("/Users/me/app"));
        assert_eq!(trust.param("provider"), Some("Antigravity"));
        let settings = failed("settings", "change", json!("line 3: expected a comma"));
        assert_eq!(settings.code, ErrorCode::ProviderSettingsBroken);
        assert_eq!(settings.param("detail"), Some("line 3: expected a comma"));
        let worktree = failed("worktree", "taken", Value::Null);
        assert_eq!(worktree.code, ErrorCode::WorktreeFailed);
        assert_eq!(worktree.param("reason"), Some("taken"));
        let disk = failed("refused", "OSError", json!("No space left on device"));
        assert_eq!(disk.code, ErrorCode::ProviderFailed);
        assert_eq!(disk.param("detail"), Some("No space left on device"));
    }

    #[test]
    fn a_program_that_never_spoke_says_why_where_it_can() {
        let code = |code: Value, said: Value| {
            never_spoke(&json!({ "code": code, "said": said })).map(|error| error.code)
        };
        let missing = code(json!(127), json!("agy is not installed yet"));
        assert_eq!(missing, Some(ErrorCode::ProviderNotInstalled));
        let settings = code(json!(78), Value::Null);
        assert_eq!(settings, Some(ErrorCode::ProviderSettingsBroken));
        let other = code(json!(1), json!("cannot open the database"));
        assert_eq!(other, Some(ErrorCode::ProviderFailed));
        assert_eq!(code(json!(-9), Value::Null), None);
        assert_eq!(code(Value::Null, Value::Null), None);
    }
}
