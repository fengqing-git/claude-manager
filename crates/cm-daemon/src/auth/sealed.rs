//! `<data>/auth/state.json`: what the sign-in needs across restarts besides its secret: the
//! person's profile, since when the server can't be reached, and changes still to report to
//! the server. It is sealed with an HMAC whose key lives in the secret store, so an edited
//! file is unusable rather than useful. Files written by earlier versions also hold a pass
//! and a clock floor; those fields are ignored.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use super::files;
use super::wire::Me;

const VERSION: u32 = 1;
const LIMIT: u64 = 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedState {
    pub(crate) server: String,
    #[serde(default)]
    pub(crate) me: Option<Me>,
    #[serde(default)]
    pub(crate) offline_since: Option<Timestamp>,
    #[serde(default)]
    pub(crate) outbox: Outbox,
}

/// Account changes the server hasn't heard about yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Outbox {
    #[serde(default)]
    pub(crate) deletes: BTreeSet<String>,
    #[serde(default)]
    pub(crate) renames: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    v: u32,
    body: String,
    mac: String,
}

/// The saved state, if there is one and its seal holds.
pub(crate) fn load(path: &Path, key: &[u8]) -> Option<SavedState> {
    let bytes = match files::read(path, LIMIT) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return None,
        Err(error) => {
            tracing::warn!(%error, "could not read the sign-in state");
            return None;
        }
    };
    let opened = serde_json::from_slice::<Envelope>(&bytes)
        .ok()
        .filter(|envelope| envelope.v == VERSION)
        .and_then(|envelope| {
            let body = STANDARD.decode(&envelope.body).ok()?;
            let mac = STANDARD.decode(&envelope.mac).ok()?;
            let mut check = Hmac::<Sha256>::new_from_slice(key).ok()?;
            check.update(&body);
            check.verify_slice(&mac).ok()?;
            serde_json::from_slice::<SavedState>(&body).ok()
        });
    if opened.is_none() {
        tracing::warn!("the sign-in state was changed or damaged; ignoring it");
    }
    opened
}

pub(crate) fn save(path: &Path, key: &[u8], state: &SavedState) -> std::io::Result<()> {
    let body = serde_json::to_vec(state).map_err(std::io::Error::other)?;
    let mut mac = Hmac::<Sha256>::new_from_slice(key).map_err(std::io::Error::other)?;
    mac.update(&body);
    let envelope = Envelope {
        v: VERSION,
        body: STANDARD.encode(&body),
        mac: STANDARD.encode(mac.finalize().into_bytes()),
    };
    let bytes = serde_json::to_vec(&envelope).map_err(std::io::Error::other)?;
    files::write(path, &bytes)
}

/// `body` in an envelope whose MAC also covers `domain`, so one sealed file never passes for
/// another.
pub(crate) fn seal_bytes(key: &[u8], domain: &str, body: &[u8]) -> Vec<u8> {
    let envelope = Envelope {
        v: VERSION,
        body: STANDARD.encode(body),
        mac: STANDARD.encode(domain_mac(key, domain, body)),
    };
    serde_json::to_vec(&envelope).expect("an envelope serializes")
}

/// The body of an envelope [`seal_bytes`] made for `domain` with `key`.
pub(crate) fn open_bytes(key: &[u8], domain: &str, bytes: &[u8]) -> Option<Vec<u8>> {
    let envelope = serde_json::from_slice::<Envelope>(bytes)
        .ok()
        .filter(|envelope| envelope.v == VERSION)?;
    let body = STANDARD.decode(&envelope.body).ok()?;
    let mac = STANDARD.decode(&envelope.mac).ok()?;
    let mut check = Hmac::<Sha256>::new_from_slice(key).ok()?;
    check.update(domain.as_bytes());
    check.update(&[0]);
    check.update(&body);
    check.verify_slice(&mac).ok()?;
    Some(body)
}

fn domain_mac(key: &[u8], domain: &str, body: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(domain.as_bytes());
    mac.update(&[0]);
    mac.update(body);
    mac.finalize().into_bytes().to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> SavedState {
        SavedState {
            server: "https://cm.example.com/".into(),
            offline_since: Some(Timestamp::from_second(1_800_000_000).unwrap()),
            outbox: Outbox {
                deletes: ["a".to_owned()].into(),
                renames: [("b".to_owned(), "Work".to_owned())].into(),
            },
            ..SavedState::default()
        }
    }

    #[test]
    fn round_trips_only_with_its_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("auth/state.json");
        assert_eq!(load(&path, &[1; 32]), None);
        save(&path, &[1; 32], &state()).unwrap();
        assert_eq!(load(&path, &[1; 32]), Some(state()));
        assert_eq!(load(&path, &[2; 32]), None);
    }

    /// Earlier versions also kept the pass, the clock floor and the subscription in the
    /// profile; their files still open, without them.
    #[test]
    fn files_from_earlier_versions_still_load() {
        let body = serde_json::json!({
            "server": "https://cm.example.com/",
            "me": {
                "id": "user", "email": "zoe@example.com", "username": "zoe", "avatarId": null,
                "status": "active", "plan": {"code": "personal", "name": "Personal"},
                "expiresAt": "2026-12-01T00:00:00Z", "accounts": {"used": 1, "limit": 2},
                "serverTime": "2026-11-01T00:00:00Z",
            },
            "ticket": {"payload": "e30", "signature": "AA", "keyId": "0011223344556677"},
            "clock": {"floor": "2026-11-01T00:00:00Z", "offsetMs": -5},
            "offlineSince": "2026-11-02T00:00:00Z",
            "outbox": {"deletes": ["a"], "renames": {"b": "Work"}},
        });
        let body = serde_json::to_vec(&body).unwrap();
        let mut mac = Hmac::<Sha256>::new_from_slice(&[1; 32]).unwrap();
        mac.update(&body);
        let envelope = serde_json::json!({
            "v": VERSION,
            "body": STANDARD.encode(&body),
            "mac": STANDARD.encode(mac.finalize().into_bytes()),
        });
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        let loaded = load(&path, &[1; 32]).expect("an earlier version's file loads");
        assert_eq!(loaded.me.unwrap().email, "zoe@example.com");
        assert_eq!(
            loaded.offline_since,
            Some("2026-11-02T00:00:00Z".parse().unwrap())
        );
        assert!(loaded.outbox.deletes.contains("a"));
        assert_eq!(loaded.outbox.renames["b"], "Work");
    }

    #[test]
    fn sealed_bytes_open_only_for_their_domain_and_key() {
        let sealed = seal_bytes(&[1; 32], "monitoring", b"{}");
        assert_eq!(
            open_bytes(&[1; 32], "monitoring", &sealed).as_deref(),
            Some(&b"{}"[..])
        );
        assert_eq!(open_bytes(&[1; 32], "other", &sealed), None);
        assert_eq!(open_bytes(&[2; 32], "monitoring", &sealed), None);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, &sealed).unwrap();
        assert_eq!(load(&path, &[1; 32]), None, "not a sign-in state");
    }

    #[test]
    fn an_edited_file_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        save(&path, &[1; 32], &state()).unwrap();
        let mut envelope: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let mut body: SavedState =
            serde_json::from_slice(&STANDARD.decode(envelope["body"].as_str().unwrap()).unwrap())
                .unwrap();
        body.offline_since = Some(Timestamp::UNIX_EPOCH);
        envelope["body"] = STANDARD.encode(serde_json::to_vec(&body).unwrap()).into();
        std::fs::write(&path, serde_json::to_vec(&envelope).unwrap()).unwrap();
        assert_eq!(load(&path, &[1; 32]), None);
    }
}
