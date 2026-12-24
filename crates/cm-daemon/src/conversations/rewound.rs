//! What going back in a conversation from a phone leaves behind, settled as the desktop settles
//! its own (`branch/rewoundOriginal.ts`): the conversation as it was stays in the list, beside
//! the copy that took its place under the same name. It is marked as the one from before, and
//! the person's own title and the pin go on with the copy.

mod mark;

use std::collections::HashSet;
use std::time::Duration;

use cm_model::Language;
use cm_proto::chat::{ChatListEntry, ChatRef};
use cm_proto::{ApiError, ConversationLabels, InstanceTarget, PinConversation, RenameConversation};

use crate::daemon::Daemon;
use crate::remote::list::words::Language as ListLanguage;

/// Longest a phone waits for the account's list to say what a marked conversation is called by
/// itself.
const LIST_WAIT: Duration = Duration::from_secs(5);

/// Tells `left`, as it last stood, and the `copy` that took its place apart. The rewind is done
/// whatever comes of this: what is refused stays as it was, and only the log says so.
pub(crate) async fn settle_rewind(daemon: &Daemon, left: &ChatListEntry, copy: &ChatRef) {
    let Some(read) = done(super::labels(daemon, account(left)).await) else {
        return;
    };
    let labels = read.labels;
    let label = labels
        .iter()
        .find(|label| label.session == left.chat.session);
    let title = label.and_then(|label| label.title.as_deref());
    let own = title.map(mark::unmarked);
    let is_marked = own != title;
    if let Some(own) = own
        && !(is_marked && is_automatic(daemon, left, own).await)
    {
        rename(daemon, copy, own).await;
    }
    if label.is_some_and(|label| label.pinned) && pin(daemon, copy, true).await {
        pin(daemon, &left.chat, false).await;
    }
    // Marked by an earlier rewind: once is enough.
    if is_marked {
        return;
    }
    let language = daemon.language();
    let name = match own {
        Some(own) => own.to_owned(),
        None => automatic(daemon, left, language).await,
    };
    let taken: HashSet<&str> = labels
        .iter()
        .filter_map(|label| label.title.as_deref())
        .collect();
    let marked = mark::marked(&name, language, &taken);
    rename(daemon, &left.chat, &marked).await;
}

fn account(left: &ChatListEntry) -> InstanceTarget {
    InstanceTarget {
        instance: left.chat.instance.to_string(),
    }
}

/// What the lists call it while the person gave it no title.
async fn automatic(daemon: &Daemon, left: &ChatListEntry, language: Language) -> String {
    let titles = &daemon.chat_titles;
    titles.ready([left.chat.instance]).await;
    titles.title(left, ListLanguage::of(Some(language.as_str())))
}

/// Whether `title`, found behind a mark, is one the conversation has by itself, not the
/// person's: the copy then goes by its own, also once Claude Code gives it a better one.
async fn is_automatic(daemon: &Daemon, left: &ChatListEntry, title: &str) -> bool {
    if left.title == title {
        return true;
    }
    let read = super::index_besides_windows(daemon, account(left));
    let Ok(Ok(index)) = tokio::time::timeout(LIST_WAIT, read).await else {
        return false;
    };
    index
        .conversations
        .iter()
        .filter(|indexed| indexed.session == left.chat.session)
        .flat_map(|indexed| [&indexed.title, &indexed.given_title, &indexed.prompt])
        .any(|name| name.as_deref() == Some(title))
}

async fn rename(daemon: &Daemon, chat: &ChatRef, title: &str) {
    let params = RenameConversation {
        instance: chat.instance.to_string(),
        session: chat.session.clone(),
        title: Some(title.to_owned()),
    };
    done(super::rename(daemon, params).await);
}

/// Whether it was done.
async fn pin(daemon: &Daemon, chat: &ChatRef, pinned: bool) -> bool {
    let params = PinConversation {
        instance: chat.instance.to_string(),
        session: chat.session.clone(),
        pinned,
    };
    done(super::pin(daemon, params).await).is_some()
}

/// Nothing where it was refused, which only the log hears of.
fn done(answer: Result<ConversationLabels, ApiError>) -> Option<ConversationLabels> {
    answer
        .inspect_err(|error| {
            tracing::warn!(code = %error.code, "could not name or pin a conversation of a phone's rewind");
        })
        .ok()
}
