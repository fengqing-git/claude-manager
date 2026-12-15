//! Who may use developer mode: whoever is signed in, when the store says they are a developer
//! (`GET /v1/developer/me`), whatever their tier.

use std::sync::Arc;

use async_trait::async_trait;
use cm_proto::PublisherTier;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use crate::auth::Auth;
use crate::auth::client::Call;

/// The most of the store's answer read.
const ANSWER_LIMIT: usize = 64 * 1024;

/// A developer at the store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Developer {
    /// Their id at the store, which a plugin's document names as its developer.
    pub(crate) id: String,
    /// The name shown with their plugins.
    pub(crate) name: String,
    pub(crate) tier: PublisherTier,
    pub(crate) suspended: bool,
}

/// What the store said of the person signed in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Lookup {
    Developer(Developer),
    /// Not a developer, or the store is closed to them.
    NotDeveloper,
    SignedOut,
    /// The store could not be asked or answered something else.
    Unreachable(String),
}

/// The person signed in, and the store's word on them.
#[async_trait]
pub(crate) trait Developers: Send + Sync {
    /// `None` when nobody is signed in, `Some(None)` until the server has said who.
    fn signed_in(&self) -> Option<Option<String>>;
    /// Bumped whenever who is signed in may have changed.
    fn changes(&self) -> Option<watch::Receiver<u64>>;
    async fn me(&self) -> Lookup;
}

pub(crate) struct StoreDevelopers {
    auth: Arc<Auth>,
}

impl StoreDevelopers {
    pub(crate) fn new(auth: Arc<Auth>) -> Self {
        Self { auth }
    }
}

#[derive(Deserialize)]
struct Wire {
    id: String,
    name: String,
    tier: PublisherTier,
    state: String,
}

#[async_trait]
impl Developers for StoreDevelopers {
    fn signed_in(&self) -> Option<Option<String>> {
        self.auth.signed_in_user()
    }

    fn changes(&self) -> Option<watch::Receiver<u64>> {
        self.auth.watch_changes()
    }

    async fn me(&self) -> Lookup {
        if !self.auth.is_signed_in() {
            return Lookup::SignedOut;
        }
        let call = Call::get("/v1/developer/me").limit(ANSWER_LIMIT);
        match self.auth.authed_detailed(call).await {
            Ok(bytes) => read(&bytes),
            Err(refusal) if refusal.is("not_developer") || refusal.is("store_closed") => {
                Lookup::NotDeveloper
            }
            Err(refusal) if refusal.error.code == cm_proto::ErrorCode::AuthRequired => {
                Lookup::SignedOut
            }
            Err(refusal) => Lookup::Unreachable(refusal.error.message),
        }
    }
}

fn read(bytes: &[u8]) -> Lookup {
    let Ok(wire) = serde_json::from_slice::<Wire>(bytes) else {
        return Lookup::Unreachable("the store's answer could not be read".to_owned());
    };
    let is_id = uuid::Uuid::try_parse(&wire.id)
        .is_ok_and(|parsed| parsed.hyphenated().to_string() == wire.id);
    let name = wire.name.trim();
    if !is_id || name.is_empty() || name.chars().count() > 40 || name.chars().any(char::is_control)
    {
        return Lookup::Unreachable("the store's answer is not one this app takes".to_owned());
    }
    Lookup::Developer(Developer {
        id: wire.id,
        name: name.to_owned(),
        tier: wire.tier,
        // Anything but active counts as suspended.
        suspended: wire.state != "active",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_store_answer_about_a_developer() {
        let answer = br#"{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"Sky Studio",
            "tier":"partner","state":"active","quotas":{},"createdAt":"2026-12-12T09:10:00Z"}"#;
        assert_eq!(
            read(answer),
            Lookup::Developer(Developer {
                id: "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f".into(),
                name: "Sky Studio".into(),
                tier: PublisherTier::Partner,
                suspended: false,
            })
        );
        let suspended = br#"{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"Sky",
            "tier":"regular","state":"suspended"}"#;
        assert!(matches!(read(suspended), Lookup::Developer(developer) if developer.suspended));
        let odd = br#"{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"Sky",
            "tier":"regular","state":"paused"}"#;
        assert!(matches!(read(odd), Lookup::Developer(developer) if developer.suspended));
    }

    #[test]
    fn an_answer_it_cannot_trust_is_no_answer() {
        for answer in [
            &br#"{"id":"not-a-uuid","name":"Sky","tier":"regular","state":"active"}"#[..],
            br#"{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"","tier":"regular","state":"active"}"#,
            br#"{"id":"b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f","name":"Sky","tier":"emperor","state":"active"}"#,
            b"<html>",
        ] {
            assert!(matches!(read(answer), Lookup::Unreachable(_)));
        }
    }
}
