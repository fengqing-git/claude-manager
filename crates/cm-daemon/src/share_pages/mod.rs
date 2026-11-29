//! Static pages the Claude in an account's Linux publishes with the built-in `cm-pages` MCP
//! server, hosted by the share server at a public link (`docs/share-pages.md`). The person chose
//! that Claude publishes without asking, so this side keeps it safe: only the files a page may
//! hold, read from Linux without following links, checked against the server's own rules
//! before anything is sent, uploaded as the signed-in person, and every change announced so
//! the app's list follows. The App manages the same pages over `sharePage.*`.

mod collect;
mod flows;
mod messages;
mod pack;
mod request;
mod rules;
mod server;
mod service;
mod slots;
#[cfg(test)]
pub(crate) mod stand_in;
mod tool;
mod upload;

use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::Event;

pub(crate) use self::server::AuthServer;
pub(crate) use self::tool::{ALLOW_RULE, Caller, SERVER_ID, SERVER_NAME, serve};
#[cfg(all(feature = "fake", unix))]
pub(crate) use self::tool::{Session, definitions};
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// Pages being read, packed and uploaded at once, across accounts (one per account): each
/// holds up to about 42 MiB (`docs/security.md`).
const PUBLISHING_AT_ONCE: usize = 2;
/// How long a call waits for its turn before telling Claude to try again.
const SLOT_WAIT: Duration = Duration::from_secs(20);
/// Account names the server keeps.
const MAX_ACCOUNT_NAME: usize = 64;

pub(crate) struct SharePages {
    store: StoreHandle,
    events: EventBus,
    server: Arc<dyn server::Server>,
    slots: slots::Slots,
}

impl std::fmt::Debug for SharePages {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("SharePages").finish_non_exhaustive()
    }
}

impl SharePages {
    pub(crate) fn new(
        store: StoreHandle,
        events: EventBus,
        server: Arc<dyn server::Server>,
    ) -> Arc<Self> {
        Self::waiting(store, events, server, SLOT_WAIT)
    }

    /// Calls wait at most `wait` for their turn to publish.
    fn waiting(
        store: StoreHandle,
        events: EventBus,
        server: Arc<dyn server::Server>,
        wait: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            events,
            server,
            slots: slots::Slots::new(PUBLISHING_AT_ONCE, wait),
        })
    }

    /// Whether `instance`'s Claude may use the tools now: not turned off for the account, and
    /// someone signed in. Answers who (`None` while the server has not said yet). Checked on
    /// every call, and again before a page is read and before it is sent.
    async fn admit(&self, instance: InstanceId) -> Result<Option<String>, String> {
        let disabled = self.store.call(|store| store.mcp_disabled()).await;
        match disabled {
            Ok(rows)
                if rows
                    .iter()
                    .any(|row| row.server == SERVER_ID && row.instance == instance) =>
            {
                return Err(messages::TURNED_OFF.into());
            }
            Ok(_) => {}
            Err(_) => {
                return Err("Claude Manager could not read its settings; try again later".into());
            }
        }
        self.server
            .signed_in_user()
            .ok_or_else(|| messages::SIGNED_OUT.into())
    }

    /// Admits `instance` again, for the same person as when the call started.
    async fn readmit(&self, instance: InstanceId, user: &Option<String>) -> Result<(), String> {
        if self.admit(instance).await? == *user {
            Ok(())
        } else {
            Err(messages::SOMEONE_ELSE.into())
        }
    }

    /// The account a page is published from, as the server keeps it.
    async fn account(&self, instance: InstanceId) -> Option<server::AccountRef> {
        let found = self
            .store
            .call(move |store| store.instance(instance))
            .await
            .ok()
            .flatten()?;
        account_ref(instance.to_string(), found.name.as_str())
    }

    fn changed(&self) {
        self.events.publish(Event::SharePagesChanged);
    }
}

/// An account as the server takes it: its name without the characters the server refuses,
/// trimmed and cut to length, or no account at all when nothing is left, so a name never fails
/// a publish.
fn account_ref(id: String, name: &str) -> Option<server::AccountRef> {
    let visible: String = name
        .chars()
        .filter(|c| !rules::is_hidden_character(*c))
        .collect();
    let cut: String = visible.trim().chars().take(MAX_ACCOUNT_NAME).collect();
    let name = cut.trim();
    rules::is_display_text(name, MAX_ACCOUNT_NAME).then(|| server::AccountRef {
        id,
        name: name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_names_are_cleaned_the_way_the_server_checks_them() {
        let named = |name: &str| account_ref("id".into(), name).map(|account| account.name);
        assert_eq!(named("Work").as_deref(), Some("Work"));
        assert_eq!(named("Work\u{2028}Space").as_deref(), Some("WorkSpace"));
        assert_eq!(named(" \u{202e}Q4\u{2065} ").as_deref(), Some("Q4"));
        assert_eq!(named("\u{200b}\u{feff}"), None);
        assert_eq!(named("   "), None);
        let long = format!("{} tail", "名".repeat(MAX_ACCOUNT_NAME - 1));
        let cut = named(&long).unwrap();
        assert_eq!(
            cut.chars().count(),
            MAX_ACCOUNT_NAME - 1,
            "cut, then trimmed"
        );
        assert!(rules::is_display_text(&cut, MAX_ACCOUNT_NAME));
    }
}
