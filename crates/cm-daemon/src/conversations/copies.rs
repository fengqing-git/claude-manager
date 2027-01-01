//! What is shown of a conversation that goes on as a copy (`cm_store::ConversationCopyRecord`).
//! Claude Code calls each `… (Branch)` after the first message it holds, and one made after a
//! compaction begins in whichever folder the work was in by then. To the person it is the
//! conversation it goes on from: it is listed in that one's folder, by that one's title until
//! they give it another. So it is in every account that lists it, whichever it was made in.

use std::collections::HashMap;

use cm_conversations::{MAX_TITLE, Rules, one_line};
use cm_model::InstanceId;
use cm_proto::ApiError;
use cm_store::ConversationCopyRecord;

use crate::store_handle::StoreHandle;

/// The copies an account goes by, by the session of each.
#[derive(Debug, Default)]
pub(crate) struct Copies(HashMap<String, ConversationCopyRecord>);

impl Copies {
    pub(crate) fn new(copies: Vec<ConversationCopyRecord>) -> Self {
        let by_session = copies.into_iter().map(|copy| (copy.session.clone(), copy));
        Self(by_session.collect())
    }

    pub(crate) async fn of(store: &StoreHandle, instance: InstanceId) -> Result<Self, ApiError> {
        let copies = store
            .call(move |store| store.conversation_copies(instance))
            .await?;
        Ok(Self::new(copies))
    }

    pub(crate) fn get(&self, session: &str) -> Option<&ConversationCopyRecord> {
        self.0.get(session)
    }

    /// [`shown_title`] of `session`, or its title as it is where it is no copy.
    pub(crate) fn title(
        &self,
        session: &str,
        title: Option<String>,
        is_custom: bool,
    ) -> (Option<String>, bool) {
        match self.get(session) {
            Some(copy) => shown_title(copy, title, is_custom),
            None => (title, is_custom),
        }
    }
}

/// What is kept of `session` as a copy; none where it is not one.
pub(crate) async fn copy_of(
    store: &StoreHandle,
    instance: InstanceId,
    session: &str,
) -> Result<Option<ConversationCopyRecord>, ApiError> {
    let session = session.to_owned();
    store
        .call(move |store| store.conversation_copy(instance, &session))
        .await
}

/// The session `session` goes on from where it is a copy: the first of those that were copied one
/// after the other, whose id it still goes by to Claude and to the shared notes.
pub(crate) async fn known_as(
    store: &StoreHandle,
    instance: InstanceId,
    session: &str,
) -> Option<String> {
    match copy_of(store, instance, session).await {
        Ok(copy) => copy?.notes,
        Err(error) => {
            tracing::warn!(%instance, code = %error.code, "whether a conversation is a copy could not be read");
            None
        }
    }
}

/// The folder that an account with `rules` has `copy` in, whose record says `own`: the one of the
/// original, unless of the two the account has only the other.
pub(crate) fn listed_cwd<'a>(
    copy: &'a ConversationCopyRecord,
    own: &'a str,
    rules: &Rules,
) -> &'a str {
    let has = |cwd: &str| rules.host_path(cwd).is_some();
    match &copy.cwd {
        Some(cwd) if has(cwd) || !has(own) => cwd,
        _ => own,
    }
}

/// Whether `title` is what Claude Code itself called the copy.
pub(crate) fn is_made_title(copy: &ConversationCopyRecord, title: &str) -> bool {
    copy.made_title.as_deref() == Some(&*one_line(title, MAX_TITLE))
}

/// The title to show of `copy`, whose record has `title`, given with `/rename` where `is_custom`,
/// and whether the person gave it in Claude Code: that of the original, until they do.
pub(crate) fn shown_title(
    copy: &ConversationCopyRecord,
    title: Option<String>,
    is_custom: bool,
) -> (Option<String>, bool) {
    let is_made = title
        .as_deref()
        .is_some_and(|title| is_made_title(copy, title));
    if is_custom && !is_made {
        return (title, true);
    }
    match &copy.title {
        Some(original) => (Some(original.clone()), copy.is_title_custom),
        None => (title.filter(|_| !is_made), false),
    }
}

#[cfg(test)]
mod tests {
    use cm_conversations::Folder;
    use jiff::Timestamp;

    use super::*;

    const COPY: &str = "2b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const ORIGINAL: &str = "1b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const MADE: &str = "Hello there (Branch)";

    fn copy(title: Option<&str>, is_title_custom: bool) -> ConversationCopyRecord {
        ConversationCopyRecord {
            session: COPY.into(),
            copied_from: Some(ORIGINAL.into()),
            notes: Some(ORIGINAL.into()),
            cwd: Some("/Users/me/app".into()),
            title: title.map(str::to_owned),
            is_title_custom,
            made_title: Some(MADE.into()),
            copied_at: Timestamp::UNIX_EPOCH,
            is_anothers: false,
        }
    }

    #[test]
    fn a_copy_is_in_the_folder_of_its_original_where_the_account_has_that() {
        let sharing = |paths: &[&str]| {
            let folders = paths.iter().map(|path| Folder::new(path, path));
            Rules::new(folders.collect())
        };
        let copy = copy(None, false);
        let (all, below, elsewhere) = ("/Users/me/app", "/Users/me/app/web", "/home/me/app");
        for (shared, own, expected) in [
            (&[all][..], below, all),
            // Another account that shares more made it.
            (&[below], below, below),
            // Neither is on this computer.
            (&[], elsewhere, all),
        ] {
            let listed = listed_cwd(&copy, own, &sharing(shared));
            assert_eq!(listed, expected, "{shared:?}");
        }
    }

    #[test]
    fn a_copy_goes_by_the_originals_title_until_the_person_gives_it_another() {
        let named = copy(Some("Release desk"), true);
        let unnamed = copy(Some("Hello there"), false);
        let untitled = copy(None, false);
        let kept = |title: &str| Some(title.to_owned());
        for (copy, title, is_custom, expected) in [
            (&named, Some(MADE), true, (kept("Release desk"), true)),
            // Claude Code's title for it lies too far back in its record, or it made one up.
            (&named, None, false, (kept("Release desk"), true)),
            (
                &named,
                Some("Said hello"),
                false,
                (kept("Release desk"), true),
            ),
            (&named, Some("My own"), true, (kept("My own"), true)),
            (&unnamed, Some(MADE), true, (kept("Hello there"), false)),
            (&unnamed, Some("My own"), true, (kept("My own"), true)),
            // The list then goes by the first message, as it did for the original.
            (&untitled, Some(MADE), true, (None, false)),
            (
                &untitled,
                Some("Said hello"),
                false,
                (kept("Said hello"), false),
            ),
            (&untitled, None, false, (None, false)),
        ] {
            let shown = shown_title(copy, title.map(str::to_owned), is_custom);
            assert_eq!(shown, expected, "{title:?} of {:?}", copy.title);
        }
    }

    #[test]
    fn only_a_copy_goes_by_another_title() {
        let copies = Copies::new(vec![copy(Some("Release desk"), true)]);
        let made = || Some(MADE.to_owned());
        assert_eq!(copies.title(ORIGINAL, made(), true), (made(), true));
        assert_eq!(
            copies.title(COPY, made(), true),
            (Some("Release desk".to_owned()), true)
        );
    }

    /// Lists and the bridge clean titles alike, whatever Claude Code wrote.
    #[test]
    fn claude_codes_title_is_known_however_it_was_cleaned() {
        let copy = copy(None, false);
        assert!(is_made_title(&copy, "Hello  there\t(Branch)\n"));
        assert!(!is_made_title(&copy, "Hello there"));
    }
}
