//! How the app's list has the conversation: `agy` keeps none that could be asked, so each is
//! written down as soon as it has a name, and again after every turn.

use async_trait::async_trait;
use cm_conversations::{MAX_TITLE, PromptTitle, one_line, prompt_title};
use cm_instance::without_agy_keys;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::Timestamp;
use cm_proto::{ApiError, ProviderSignIn, ProviderStatus};
use cm_store::ProviderConversation;

use crate::chat::runner::folder_name;
use crate::store_handle::StoreHandle;

/// Where conversations are written down.
#[async_trait]
pub(crate) trait Listing: Send + Sync {
    async fn note(
        &self,
        account: InstanceId,
        conversation: ProviderConversation,
    ) -> Result<(), ApiError>;
}

#[async_trait]
impl Listing for StoreHandle {
    async fn note(
        &self,
        account: InstanceId,
        conversation: ProviderConversation,
    ) -> Result<(), ApiError> {
        self.call(move |store| store.note_provider_conversation(account, &conversation))
            .await
    }
}

/// What the conversation is called, as far as it was heard.
#[derive(Debug, Default)]
pub(super) struct Title {
    /// The name `agy` gave it.
    pub(super) name: Option<String>,
    /// What was first said in it.
    pub(super) first_words: Option<String>,
    /// When it was last spoken in, as the list was told here.
    pub(super) listed_at: Option<Timestamp>,
}

impl Title {
    fn name(&self) -> Option<String> {
        let name = self.name.as_deref().map(|name| one_line(name, MAX_TITLE));
        name.filter(|name| !name.is_empty())
    }

    /// In the list's order (`docs/conversation-sync.md`), as for a conversation with Claude; a
    /// name the person gave in the app is the list's own, above all of these.
    pub(super) fn of(&self, cwd: &str) -> String {
        let of_words = || self.first()?.title;
        self.name()
            .or_else(of_words)
            .unwrap_or_else(|| folder_name(cwd))
    }

    /// Its first words, without a key that is among them: Linux tells of them the same way.
    fn first(&self) -> Option<PromptTitle> {
        let words = without_agy_keys(self.first_words.as_deref()?);
        Some(prompt_title(&words))
    }

    /// How its first words begin; empty for nothing but a paste.
    fn preview(&self) -> Option<String> {
        let first = self.first()?;
        let of_a_paste = first.is_paste_only.then(String::new);
        first.title.or(of_a_paste)
    }

    /// `conversation` as the list is to have it, spoken in at `now`.
    pub(super) fn listed(
        &self,
        conversation: &str,
        cwd: &str,
        now: Timestamp,
    ) -> ProviderConversation {
        ProviderConversation {
            conversation: conversation.to_owned(),
            provider: Provider::Antigravity,
            cwd: cwd.to_owned(),
            title: self.name(),
            preview: self.preview(),
            is_headless: false,
            created_at: now,
            updated_at: now,
        }
    }
}

/// Whether the key that `status` tells of may look like any other word: the service at an address
/// of the person's own makes it. Only Linux has it, and tells of the first words without it.
pub(super) fn has_unknown_key(status: Option<&ProviderStatus>) -> bool {
    status.is_some_and(|status| matches!(status.sign_in, ProviderSignIn::ApiKey { host: Some(_) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_called_by_its_name_then_its_first_words_then_its_folder() {
        let mut title = Title::default();
        assert_eq!(title.of("/Users/me/app/"), "app");
        assert_eq!(title.preview(), None);
        title.first_words = Some("Fix the login page\nand the rest".into());
        assert_eq!(title.of("/Users/me/app"), "Fix the login page");
        title.name = Some("\u{7}".into());
        assert_eq!(title.of("/Users/me/app"), "Fix the login page");
        title.name = Some(" Login\npage ".into());
        assert_eq!(title.of("/Users/me/app"), "Login page");
        let listed = title.listed("s1", "/Users/me/app", Timestamp::UNIX_EPOCH);
        assert_eq!(listed.title.as_deref(), Some("Login page"));
        assert_eq!(listed.preview.as_deref(), Some("Fix the login page"));
        title.first_words = Some("<pasted_content>\n---\n</pasted_content>".into());
        assert_eq!(title.preview().as_deref(), Some(""));
    }

    #[test]
    fn a_key_in_the_first_words_is_in_no_list() {
        let old = format!("AIza{}", "Fake-".repeat(7));
        let title = Title {
            first_words: Some(format!("GEMINI_API_KEY=old-one is refused, {old} too")),
            ..Title::default()
        };
        let shown = "GEMINI_API_KEY=••• is refused, ••• too";
        assert_eq!(title.of("/Users/me/app"), shown);
        let listed = title.listed("s1", "/Users/me/app", Timestamp::UNIX_EPOCH);
        assert_eq!(listed.preview.as_deref(), Some(shown));
    }
}
