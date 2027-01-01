//! `conversations.link` and `conversations.fillInLinks`: whose sub-session a conversation is, as
//! the account has it down for its lists and for the rules of sub-sessions alike
//! (`conversations::Links`, which tells everybody of a change).

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{ApiError, ClientKind, FillInLinks, LinkConversation, MAX_FILLED_IN_LINKS};
use jiff::Timestamp;

use super::requests;
use crate::chat::{ChatService, hear_others, runs_apart};
use crate::daemon::Daemon;
use crate::resolve;

/// The last release whose windows kept links of their own over the account's, and handed all of
/// them over with `conversations.link` each time they were opened, however old.
const LAST_WITH_ITS_OWN: [u32; 3] = [0, 1, 73];

/// What a link that is asked for says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Linking {
    /// Somebody puts the conversation there now: the latest counts.
    Asked,
    /// It was there once, as a window remembers: it counts where the account never heard.
    Remembered,
}

impl Linking {
    /// `conversations.link` from `client`, whose hello said it is at `version`.
    pub(crate) fn of(client: ClientKind, version: &str) -> Self {
        let is_before = || release(version).is_some_and(|release| release <= LAST_WITH_ITS_OWN);
        match client {
            // Built with this daemon it is none of those, whatever number a build goes by.
            ClientKind::Gui if version != cm_proto::VERSION && is_before() => Self::Remembered,
            ClientKind::Gui | ClientKind::Cli | ClientKind::Plugin => Self::Asked,
        }
    }
}

/// `0.1.73` as its numbers.
fn release(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.split('.').map(|part| part.parse().ok());
    let release = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(release)
}

/// `conversations.link`.
pub(crate) async fn link(
    daemon: &Daemon,
    params: LinkConversation,
    linking: Linking,
) -> Result<(), ApiError> {
    let link = requests::checked_link(params.session, params.parent, params.title)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let link = named_now(&daemon.chat, id, link);
    if is_apart(daemon, id, &link) {
        return match linking {
            Linking::Asked => Err(ApiError::invalid_request(
                "a conversation a plugin opened is nobody's sub-session, and has none",
            )
            .with_param("reason", "plugin_conversation")),
            // Refused, the window would say it again and again.
            Linking::Remembered => Ok(()),
        };
    }
    let is_linked = link.parent.is_some();
    if let (Some(parent), Linking::Asked) = (&link.parent, linking) {
        // It closes a circle where the list shows one: by the word of another account too.
        hear_others(&daemon.chat, id, parent).await;
    }
    let chats = Arc::clone(&daemon.chat);
    let is_changed = daemon
        .store
        .call(move |store| {
            let requests::Link {
                session,
                parent,
                title,
            } = named_now(&chats, id, link);
            let (title, now) = (title.as_deref(), Timestamp::now());
            let Some(parent) = parent else {
                return store.unlink_conversation(id, &session, now);
            };
            match linking {
                Linking::Asked => store.link_conversation(id, &session, &parent, title, now),
                Linking::Remembered => {
                    store.fill_in_conversation_link(id, &session, &parent, title, now)
                }
            }
        })
        .await?;
    if is_changed {
        tracing::info!(instance = %id, is_linked, ?linking, "linked a sub-session to its conversation");
    }
    Ok(())
}

/// `link` by the ids its two conversations go by now: either may have been named again since.
fn named_now(chats: &ChatService, id: InstanceId, link: requests::Link) -> requests::Link {
    requests::Link {
        session: chats.id_now(id, link.session),
        parent: link.parent.map(|parent| chats.id_now(id, parent)),
        title: link.title,
    }
}

/// Whether `link` puts a conversation under another and a plugin opened either: that one stands by
/// itself for as long as it runs (`sub_sessions::family`).
fn is_apart(daemon: &Daemon, id: InstanceId, link: &requests::Link) -> bool {
    link.parent.as_ref().is_some_and(|parent| {
        let mut linked = [&link.session, parent].into_iter();
        linked.any(|session| runs_apart(&daemon.chat, id, session))
    })
}

/// `conversations.fillInLinks`. A link that reads wrong is left out, and the others count.
pub(crate) async fn fill_in_links(daemon: &Daemon, params: FillInLinks) -> Result<(), ApiError> {
    if params.links.len() > MAX_FILLED_IN_LINKS {
        return Err(ApiError::invalid_request("too many links").with_param("links", "tooMany"));
    }
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let links: Vec<requests::Link> = params
        .links
        .into_iter()
        .filter_map(|kept| requests::checked_link(kept.session, Some(kept.parent), kept.title).ok())
        .map(|link| named_now(&daemon.chat, id, link))
        .filter(|link| !is_apart(daemon, id, link))
        .collect();
    let filled = daemon
        .store
        .call(move |store| {
            let (mut filled, now) = (0_usize, Timestamp::now());
            for link in &links {
                let (Some(parent), title) = (&link.parent, link.title.as_deref()) else {
                    continue;
                };
                let is_news =
                    store.fill_in_conversation_link(id, &link.session, parent, title, now)?;
                filled += usize::from(is_news);
            }
            Ok(filled)
        })
        .await?;
    if filled > 0 {
        tracing::info!(instance = %id, filled, "took over links a window had kept by itself");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_window_that_kept_its_own_links_speaks_from_memory() {
        use ClientKind::{Cli, Gui, Plugin};
        for version in ["0.1.73", "0.1.40", "0.0.9"] {
            assert_eq!(Linking::of(Gui, version), Linking::Remembered, "{version}");
            assert_eq!(Linking::of(Cli, version), Linking::Asked, "{version}");
            assert_eq!(Linking::of(Plugin, version), Linking::Asked, "{version}");
        }
        for version in [
            "0.1.74",
            "0.2.0",
            "1.0.0",
            cm_proto::VERSION,
            "",
            "0.1",
            "0.1.x",
        ] {
            assert_eq!(Linking::of(Gui, version), Linking::Asked, "{version}");
        }
    }
}
