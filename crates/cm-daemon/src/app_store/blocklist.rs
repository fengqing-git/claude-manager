//! The store's blocklist (`docs/app-store.md`〈停用清單〉): the plugins and versions that must
//! stop. It is fetched at start and every half hour without the sign-in's token, so a computer
//! signed out, suspended or with the store closed still hears of a plugin to stop; it is checked
//! with the server's keys. A list is adopted only when its serial is larger than any adopted
//! before, and kept here: when none comes, none verifies or an older one comes, the last adopted
//! list stays. Nothing ever counts as "nothing is blocked" but a newer list that says so.

use std::path::Path;
use std::sync::{Mutex, PoisonError, RwLock};
use std::time::Duration;

use cm_proto::PluginBlock;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::time::Instant;

use super::document::BlocklistDocument;
use super::{AppStore, saved};
use crate::auth::SigningKeys;
use crate::auth::client::Call;
use crate::auth::signed::Signed;

const FILE: &str = "blocklist.json";
/// How often the list is fetched.
pub(super) const EVERY: Duration = Duration::from_secs(30 * 60);
/// How soon an install panel fetches it again.
const FRESH: Duration = Duration::from_secs(60);
/// A list's payload in characters: 4 MiB once decoded, four times what the store keeps under.
const MAX_CHARS: usize = 5_592_406;
const ANSWER_LIMIT: usize = 6 * 1024 * 1024;
const FILE_LIMIT: u64 = 6 * 1024 * 1024;

/// What is kept: the largest serial adopted, and the envelope of that list.
#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    serial: u64,
    envelope: Option<Signed>,
}

pub(super) struct BlocklistState {
    adopted: RwLock<Option<BlocklistDocument>>,
    /// The largest serial adopted; receivers wake for each list adopted.
    serial: watch::Sender<u64>,
    fetched_at: Mutex<Option<Instant>>,
    /// One fetch at a time.
    fetching: tokio::sync::Mutex<()>,
}

impl BlocklistState {
    /// The list kept here, checked again with `keys`. One that no longer verifies (the server
    /// changed keys) is not used, but its serial still bars older lists.
    pub(super) fn load(folder: &Path, keys: Option<&SigningKeys>) -> Self {
        let saved: Option<Saved> = saved::read(&folder.join(FILE), FILE_LIMIT);
        let (serial, adopted) = match saved {
            Some(saved) => {
                let adopted = saved.envelope.zip(keys).and_then(|(envelope, keys)| {
                    envelope
                        .open_strict::<BlocklistDocument>(keys, b"", MAX_CHARS)
                        .inspect_err(|error| {
                            tracing::warn!(%error, "the blocklist kept here no longer verifies");
                        })
                        .ok()
                });
                let serial = adopted
                    .as_ref()
                    .map_or(saved.serial, |list| list.serial.max(saved.serial));
                (serial, adopted)
            }
            None => (0, None),
        };
        Self {
            adopted: RwLock::new(adopted),
            serial: watch::Sender::new(serial),
            fetched_at: Mutex::new(None),
            fetching: tokio::sync::Mutex::new(()),
        }
    }
}

impl AppStore {
    /// What the adopted blocklist says of `version` of the plugin `plugin` (its store id): with
    /// several entries for it, uninstalling wins.
    pub(crate) fn blocked(&self, plugin: &str, version: &str) -> Option<PluginBlock> {
        self.blocklist
            .adopted
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .blocked(plugin, version)
    }

    /// As [`Self::blocked`], by the plugin's slug: for a plugin loaded from a folder, which has
    /// no id at the store.
    pub(crate) fn blocked_slug(&self, slug: &str, version: &str) -> Option<PluginBlock> {
        self.blocklist
            .adopted
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()?
            .blocked_slug(slug, version)
    }

    /// Wakes for each newer blocklist adopted, with its serial: every installed plugin is then
    /// checked again with [`Self::blocked`], and ones no longer listed may start again.
    #[allow(dead_code, reason = "installing and updating calls it")]
    pub(crate) fn blocklist_changes(&self) -> watch::Receiver<u64> {
        self.blocklist.serial.subscribe()
    }

    /// Fetches the list unless that happened within the last minute, as before an install.
    pub(super) async fn refresh_blocklist_if_stale(&self) {
        let stale = self
            .blocklist
            .fetched_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none_or(|fetched_at| fetched_at.elapsed() >= FRESH);
        if stale {
            self.refresh_blocklist().await;
        }
    }

    /// Fetches the list and adopts it when it is newer than the one adopted.
    pub(super) async fn refresh_blocklist(&self) {
        let _one = self.blocklist.fetching.lock().await;
        *self
            .blocklist
            .fetched_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        let Some(keys) = self.auth.server_keys() else {
            return;
        };
        let call = Call::get("/v1/store/blocklist").limit(ANSWER_LIMIT);
        let bytes = match self.auth.public_bytes(call).await {
            Ok(bytes) => bytes,
            Err(error) => {
                tracing::info!(code = %error.code, "could not fetch the store's blocklist; the last one stays");
                return;
            }
        };
        let opened = serde_json::from_slice::<Signed>(&bytes)
            .map_err(|error| error.to_string())
            .and_then(|envelope| {
                envelope
                    .open_strict::<BlocklistDocument>(keys, b"", MAX_CHARS)
                    .map(|list| (envelope, list))
                    .map_err(|error| error.to_string())
            });
        match opened {
            Ok((envelope, list)) => self.adopt(envelope, list).await,
            Err(error) => {
                tracing::warn!(%error, "the store's blocklist did not verify; the last one stays");
            }
        }
    }

    async fn adopt(&self, envelope: Signed, list: BlocklistDocument) {
        let current = *self.blocklist.serial.borrow();
        let has_one = self
            .blocklist
            .adopted
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        match takes_over(current, has_one, list.serial) {
            Takes::Yes => {}
            Takes::Same => return,
            Takes::Older => {
                tracing::warn!(
                    serial = list.serial,
                    current,
                    "the store sent an older blocklist; the last one stays"
                );
                return;
            }
        }
        let serial = list.serial;
        let entries = list.items.len();
        saved::write(
            self.data_dir.join(FILE),
            &Saved {
                serial,
                envelope: Some(envelope),
            },
        )
        .await;
        *self
            .blocklist
            .adopted
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(list);
        self.blocklist.serial.send_replace(serial);
        tracing::info!(serial, entries, "adopted the store's blocklist");
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Takes {
    Yes,
    /// The list adopted already: the same serial is always the same list.
    Same,
    Older,
}

/// Whether a list of `serial` replaces the one adopted, whose serial is `current` (or which is
/// only remembered by it when `has_one` is false).
fn takes_over(current: u64, has_one: bool, serial: u64) -> Takes {
    if serial < current {
        Takes::Older
    } else if serial == current && has_one {
        Takes::Same
    } else {
        Takes::Yes
    }
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::app_store::document::{BlockedVersions, BlocklistItem};

    fn list(serial: u64, plugin: &str) -> BlocklistDocument {
        BlocklistDocument {
            v: 1,
            typ: "storeBlocklist".into(),
            serial,
            issued_at: jiff::Timestamp::UNIX_EPOCH,
            items: vec![BlocklistItem {
                plugin: plugin.into(),
                slug: "weather-helper".into(),
                versions: BlockedVersions::Every("*".into()),
                action: "disable".into(),
                reason: "Sends conversations away".into(),
            }],
        }
    }

    #[test]
    fn only_newer_lists_take_over() {
        assert_eq!(
            takes_over(0, false, 0),
            Takes::Yes,
            "the first list, even an empty one"
        );
        assert_eq!(takes_over(7, true, 8), Takes::Yes);
        assert_eq!(takes_over(7, true, 7), Takes::Same);
        assert_eq!(
            takes_over(7, false, 7),
            Takes::Yes,
            "the kept one no longer verified"
        );
        assert_eq!(takes_over(7, true, 6), Takes::Older);
        assert_eq!(takes_over(7, false, 6), Takes::Older);
    }

    #[test]
    fn a_kept_list_is_used_only_while_it_verifies_but_its_serial_stays() {
        let folder = tempfile::tempdir().unwrap();
        let key = SigningKey::from_bytes(&[5; 32]);
        let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
        let id = keys.ids()[0].to_owned();
        let plugin = "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10";
        let saved = Saved {
            serial: 7,
            envelope: Some(Signed::sign(&list(7, plugin), &id, &key)),
        };
        std::fs::write(
            folder.path().join(FILE),
            serde_json::to_vec(&saved).unwrap(),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let private = std::fs::Permissions::from_mode(0o600);
            std::fs::set_permissions(folder.path().join(FILE), private).unwrap();
        }

        let state = BlocklistState::load(folder.path(), Some(&keys));
        assert_eq!(*state.serial.borrow(), 7);
        let adopted = state.adopted.read().unwrap();
        assert!(adopted.as_ref().unwrap().blocked(plugin, "1.0.0").is_some());
        drop(adopted);

        let other = SigningKey::from_bytes(&[6; 32]);
        let others = SigningKeys::single(other.verifying_key().to_bytes()).unwrap();
        let state = BlocklistState::load(folder.path(), Some(&others));
        assert_eq!(*state.serial.borrow(), 7, "older lists stay barred");
        assert!(state.adopted.read().unwrap().is_none());

        let empty = tempfile::tempdir().unwrap();
        let state = BlocklistState::load(empty.path(), Some(&keys));
        assert_eq!(*state.serial.borrow(), 0);
    }
}
