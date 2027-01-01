//! The conversations with Antigravity of one folder, which the first page of a new one there offers
//! to go on with, as they were listed last (`crate::agy::conversations`).

use cm_chat::wire::{BridgeMessage, HistoryMessage, SessionSummary};
use cm_proto::ApiError;
use cm_proto::chat::Provider;
use cm_store::ProviderConversation;

use super::service::{ChatService, Live};
use super::worktree_paths::guest_folder;

/// As many as Claude's bridge lists.
const MOST: usize = 200;

impl ChatService {
    /// Those that ran where `live` does, the last spoken in first, as the bridge would list them.
    pub(super) async fn agy_sessions(&self, live: &Live) -> Result<BridgeMessage, ApiError> {
        let archive = &self.surroundings.archive;
        let noted = archive.agy_conversations(live.host.instance).await?;
        Ok(BridgeMessage::History(in_folder(noted, &live.host.cwd)))
    }
}

/// Those of `noted` that ran in `folder` of this computer, in their order.
fn in_folder(mut noted: Vec<ProviderConversation>, folder: &str) -> HistoryMessage {
    let folder = guest_folder(folder);
    noted.retain(|one| folder.as_deref() == Some(one.cwd.as_str()));
    let is_partial = noted.len() > MOST;
    noted.truncate(MOST);
    HistoryMessage::HistoryList {
        // Whoever asked goes by the answer of its own request.
        request_id: "recent".to_owned(),
        sessions: noted.into_iter().map(summary_of).collect(),
        is_partial,
    }
}

fn summary_of(one: ProviderConversation) -> SessionSummary {
    let prompt = one.preview.unwrap_or_default();
    SessionSummary {
        id: one.conversation,
        title: one.title.unwrap_or_else(|| prompt.clone()),
        prompt,
        updated_at: one.updated_at.as_millisecond() as f64,
        is_headless: one.is_headless,
        provider: Provider::Antigravity,
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn they_read_as_the_bridges_and_say_whom_they_are_with() {
        let one = |number: i64, cwd: &str, title: Option<&str>| {
            let at = Timestamp::from_millisecond(1_798_000_000_000 - number).unwrap();
            ProviderConversation {
                conversation: format!("0f4e2c1a-7b3d-4e5f-8a9b-{number:012}"),
                provider: cm_model::Provider::Antigravity,
                cwd: cwd.to_owned(),
                title: title.map(str::to_owned),
                preview: Some(format!("Fix page {number}")),
                is_headless: false,
                created_at: at,
                updated_at: at,
            }
        };
        let noted = vec![
            one(1, "/Users/me/app", Some("The login page")),
            one(2, "/Users/me/other", None),
            one(3, "/Users/me/app", None),
        ];
        let listed = serde_json::to_value(in_folder(noted, "/Users/me/app")).unwrap();
        let shown = |number: i64, title: &str| {
            json!({
                "id": format!("0f4e2c1a-7b3d-4e5f-8a9b-{number:012}"),
                "title": title,
                "prompt": format!("Fix page {number}"),
                "updatedAt": (1_798_000_000_000_i64 - number) as f64,
                "provider": "antigravity",
            })
        };
        let expected = [shown(1, "The login page"), shown(3, "Fix page 3")];
        assert_eq!(listed["sessions"], json!(expected));
        assert_eq!(listed["isPartial"], false);
    }
}
