//! Claude Code's own prompt history, which the message box's ↑ and ↓ walk as the terminal's do
//! (`chat.promptHistory`, `gui` clients only). Claude Code writes it, the app's messages too, as
//! each goes through the terminal's box; the daemon only reads it, in the account's Linux, and
//! picks the prompts the way Claude Code's ↑ does.

use cm_chat_proto::{InstanceId, RequestError, is_session_id};
use serde::{Deserialize, Serialize};

/// The most prompts ↑ goes back to, as in Claude Code.
pub const PROMPT_HISTORY_DEPTH: usize = 100;
/// The most prompts one page holds.
pub const PROMPT_HISTORY_PAGE: usize = 25;
/// The longest folder a query names, in bytes.
pub const MAX_PROMPT_HISTORY_FOLDER: usize = 4096;
/// The longest `after`: the daemon's own words for where a page starts.
const MAX_CURSOR: usize = 64;

/// Parameters of `chat.promptHistory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PromptHistoryQuery {
    pub instance: InstanceId,
    /// The folder the conversation's Claude Code runs in, as Linux names it: only prompts sent
    /// there count.
    pub folder: String,
    /// The conversation's session: its own prompts come first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub session: Option<String>,
    /// The previous page's `next`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub after: Option<String>,
}

impl PromptHistoryQuery {
    pub fn validate(&self) -> Result<(), RequestError> {
        let folder = &self.folder;
        if !folder.starts_with('/') || folder.split('/').any(|segment| segment == "..") {
            return Err(RequestError::Invalid("folder"));
        }
        if folder.len() > MAX_PROMPT_HISTORY_FOLDER {
            return Err(RequestError::TooLong {
                field: "folder",
                limit: MAX_PROMPT_HISTORY_FOLDER,
            });
        }
        if folder.chars().any(char::is_control) {
            return Err(RequestError::ControlCharacter("folder"));
        }
        if self
            .session
            .as_deref()
            .is_some_and(|session| !is_session_id(session))
        {
            return Err(RequestError::Invalid("session"));
        }
        match self.after.as_deref() {
            Some(after) if after.is_empty() || after.len() > MAX_CURSOR => {
                Err(RequestError::Invalid("after"))
            }
            _ => Ok(()),
        }
    }
}

/// A page of `chat.promptHistory`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PromptHistoryPage {
    /// Newest first, each as it was sent: pasted text back in its place.
    pub prompts: Vec<String>,
    /// Where the next page starts; none after the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub next: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";

    #[test]
    fn a_query_names_the_account_and_folder_and_nothing_unknown() {
        let query: PromptHistoryQuery =
            serde_json::from_value(json!({ "instance": INSTANCE, "folder": "/work" })).unwrap();
        assert_eq!(query.folder, "/work");
        assert_eq!((query.session, query.after), (None, None));
        let paged: PromptHistoryQuery = serde_json::from_value(json!({
            "instance": INSTANCE,
            "folder": "/work",
            "session": "11111111-2222-4333-8444-555555555555",
            "after": "9.25",
        }))
        .unwrap();
        assert_eq!(paged.after.as_deref(), Some("9.25"));
        for refused in [
            json!({ "instance": INSTANCE }),
            json!({ "folder": "/work" }),
            json!({ "instance": INSTANCE, "folder": "/work", "limit": 5 }),
        ] {
            assert!(serde_json::from_value::<PromptHistoryQuery>(refused).is_err());
        }
    }

    #[test]
    fn a_folder_is_absolute_and_bounded_and_a_session_is_an_id() {
        let query = |folder: &str, session: Option<&str>| PromptHistoryQuery {
            instance: serde_json::from_value(json!(INSTANCE)).unwrap(),
            folder: folder.to_owned(),
            session: session.map(str::to_owned),
            after: None,
        };
        let session = "11111111-2222-4333-8444-555555555555";
        assert!(query("/home/me/專案 1", Some(session)).validate().is_ok());
        assert!(query("/", None).validate().is_ok());
        for folder in ["", "work", "/work/../etc", "/work\n/x"] {
            assert!(query(folder, None).validate().is_err(), "{folder:?}");
        }
        let long = format!("/{}", "a".repeat(MAX_PROMPT_HISTORY_FOLDER));
        assert!(query(&long, None).validate().is_err());
        assert!(query("/work", Some("not-a-session")).validate().is_err());
        let mut paged = query("/work", None);
        paged.after = Some("9".repeat(MAX_CURSOR + 1));
        assert!(paged.validate().is_err());
    }

    #[test]
    fn the_last_page_says_no_next() {
        let page = PromptHistoryPage {
            prompts: vec!["fix it".to_owned()],
            next: None,
        };
        assert_eq!(
            serde_json::to_value(&page).unwrap(),
            json!({ "prompts": ["fix it"] })
        );
    }
}
