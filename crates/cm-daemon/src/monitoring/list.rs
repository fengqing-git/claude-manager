//! `GET /v1/monitoring`: which Claude sign-ins are team-managed seats, and the receiver
//! plugins their providers have installed. The server lists only salted hashes; each
//! account's sign-in is hashed here and compared, so an address that isn't listed never
//! leaves this computer, not even as a hash.

use std::collections::{BTreeSet, HashSet};
use std::time::Duration;

use serde::{Deserialize, Deserializer};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::plugins::{self, Plugin};
use crate::auth::SigningKeys;
use crate::seat_copies::Restricted;

pub(crate) const PATH: &str = "/v1/monitoring";
/// The list repeats a receiver's seat hashes in each of its plugins' documents.
pub(crate) const MAX_ANSWER: usize = 8 * 1024 * 1024;
const MAX_HASHES: usize = 100_000;
const MAX_REFRESH: Duration = Duration::from_secs(60 * 60);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListAnswer {
    salt: String,
    hashes: Vec<String>,
    refresh_seconds: u64,
    /// Signed documents, each checked on its own; older servers send none.
    #[serde(default)]
    plugins: Vec<Value>,
    /// Every listed mailbox this user may not copy, monitored or not (`crate::seat_copies`);
    /// older servers leave it out. Read apart from the rest: a bad one doesn't fail the list.
    #[serde(default, deserialize_with = "present")]
    restricted: Option<Value>,
}

/// What a list says about the seats this user may not copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CopyList {
    /// The server leaves it out, being older than it: nothing is restricted.
    Absent,
    Listed(Restricted),
    /// It can't be read, or there is no list: the last one stays.
    Unknown,
}

/// A field that is there, even as `null`.
fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

/// The listed seats, as hashes, and their plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mailboxes {
    salt: String,
    hashes: HashSet<String>,
    /// In the order they are installed.
    plugins: Vec<Plugin>,
    /// Every plugin document verified, so plugins the list no longer names may be removed.
    may_remove: bool,
    /// When to ask again.
    pub(crate) refresh: Duration,
    /// The seats this user may not copy.
    restricted: CopyList,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ListError {
    #[error("the salt is not 64 hex digits")]
    Salt,
    #[error("a hash is not 64 hex digits")]
    Hash,
    #[error("the list has more than {MAX_HASHES} entries")]
    TooLong,
    #[error("the list is not an array")]
    Shape,
}

impl Mailboxes {
    /// Nothing is monitored, as when the server has no such list.
    pub(crate) fn none(refresh: Duration) -> Self {
        Self {
            salt: String::new(),
            hashes: HashSet::new(),
            plugins: Vec::new(),
            may_remove: true,
            refresh,
            restricted: CopyList::Unknown,
        }
    }

    /// The answer, checked; the server's refresh is kept between `floor` and an hour. Plugin
    /// documents that `keys` don't verify, or that break a rule, are left out one by one, and
    /// then the list removes no plugins.
    pub(crate) fn parse(
        answer: ListAnswer,
        floor: Duration,
        keys: &SigningKeys,
    ) -> Result<Self, ListError> {
        if !is_digest(&answer.salt) {
            return Err(ListError::Salt);
        }
        if answer.hashes.len() > MAX_HASHES {
            return Err(ListError::TooLong);
        }
        let hashes = digests(answer.hashes)?;
        let salt = answer.salt.to_ascii_lowercase();
        let restricted = match answer.restricted.map(restricted_hashes) {
            None => CopyList::Absent,
            Some(Ok(hashes)) => CopyList::Listed(Restricted::new(salt.clone(), hashes)),
            Some(Err(error)) => {
                tracing::warn!(%error, "the server's list of seats this user may not copy is malformed; keeping the last one");
                CopyList::Unknown
            }
        };
        let refresh =
            Duration::from_secs(answer.refresh_seconds).clamp(floor, MAX_REFRESH.max(floor));
        let verified = plugins::verify(answer.plugins, keys, jiff::Timestamp::now());
        Ok(Self {
            salt,
            hashes,
            plugins: verified.plugins,
            may_remove: verified.is_whole,
            refresh,
            restricted,
        })
    }

    /// What the list says about the seats this user may not copy.
    #[cfg(test)]
    pub(crate) fn restricted(&self) -> &CopyList {
        &self.restricted
    }

    /// The seats this user may not copy to replace the last list with; `None` keeps it.
    pub(crate) fn copy_restrictions(&self) -> Option<Restricted> {
        match &self.restricted {
            CopyList::Listed(restricted) => Some(restricted.clone()),
            CopyList::Absent => Some(Restricted::new(self.salt.clone(), BTreeSet::new())),
            CopyList::Unknown => None,
        }
    }

    /// Whether plugins this list doesn't give a seat may be removed from it, and packages it
    /// doesn't name deleted: not when it skipped a document, which may be one of those.
    pub(crate) fn may_remove(&self) -> bool {
        self.may_remove
    }

    /// The plugins the listed seat `email` is to have, in order.
    pub(crate) fn plugins_for(&self, email: &str) -> Vec<Plugin> {
        if self.plugins.is_empty() {
            return Vec::new();
        }
        let seat = hash(&self.salt, &normalize(email));
        let mut plugins: Vec<Plugin> = self
            .plugins
            .iter()
            .filter(|plugin| plugin.is_for(&seat))
            .cloned()
            .collect();
        if plugins.len() > plugins::MAX_PER_SEAT {
            tracing::warn!(
                count = plugins.len(),
                "the list gives one seat more receiver plugins than a receiver has; installing the first {}",
                plugins::MAX_PER_SEAT
            );
            plugins.truncate(plugins::MAX_PER_SEAT);
        }
        plugins
    }

    /// The SHA-256 of every plugin listed.
    pub(crate) fn packages(&self) -> HashSet<String> {
        self.plugins
            .iter()
            .map(|plugin| plugin.sha256.clone())
            .collect()
    }

    /// `email` in the form it is reported in, if it is a listed seat.
    pub(crate) fn find(&self, email: &str) -> Option<String> {
        if self.hashes.is_empty() {
            return None;
        }
        let normalized = normalize(email);
        self.hashes
            .contains(&hash(&self.salt, &normalized))
            .then_some(normalized)
    }
}

/// Addresses are compared trimmed and in lowercase.
pub(crate) fn normalize(email: &str) -> String {
    email.trim().to_lowercase()
}

/// `sha256(salt + ':' + email)` in lowercase hex, with the salt as the server sent it.
pub(crate) fn hash(salt: &str, normalized: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(salt.as_bytes());
    digest.update(b":");
    digest.update(normalized.as_bytes());
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The hashes in lowercase, each 64 hex digits.
fn digests<T: FromIterator<String>>(hashes: Vec<String>) -> Result<T, ListError> {
    hashes
        .into_iter()
        .map(|hash| {
            is_digest(&hash)
                .then(|| hash.to_ascii_lowercase())
                .ok_or(ListError::Hash)
        })
        .collect()
}

/// `restricted` as the server sent it: at most [`MAX_HASHES`] hashes.
fn restricted_hashes(value: Value) -> Result<BTreeSet<String>, ListError> {
    let Value::Array(entries) = value else {
        return Err(ListError::Shape);
    };
    if entries.len() > MAX_HASHES {
        return Err(ListError::TooLong);
    }
    let hashes = entries
        .into_iter()
        .map(|entry| match entry {
            Value::String(hash) => Ok(hash),
            _ => Err(ListError::Hash),
        })
        .collect::<Result<Vec<_>, _>>()?;
    digests(hashes)
}

fn is_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SALT: &str = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    const FLOOR: Duration = Duration::from_secs(60);

    fn list(hashes: Vec<String>, refresh_seconds: u64) -> ListAnswer {
        ListAnswer {
            salt: SALT.into(),
            hashes,
            refresh_seconds,
            plugins: Vec::new(),
            restricted: None,
        }
    }

    fn parse(answer: ListAnswer) -> Result<Mailboxes, ListError> {
        Mailboxes::parse(answer, FLOOR, &SigningKeys::default())
    }

    #[test]
    fn hashes_the_salt_a_colon_and_the_address() {
        // printf '%s' "$SALT:dev@example.com" | shasum -a 256
        assert_eq!(
            hash(SALT, "dev@example.com"),
            "9bcdd9c19da4f458dcead9fae8864c76280bcb8a29000584515b85cbe46b3a96"
        );
    }

    #[test]
    fn finds_listed_addresses_in_any_case_and_spacing() {
        let listed = hash(SALT, "dev@example.com").to_ascii_uppercase();
        let mailboxes = parse(list(vec![listed], 300)).unwrap();
        assert_eq!(
            mailboxes.find("  Dev@Example.COM\n").as_deref(),
            Some("dev@example.com")
        );
        assert_eq!(mailboxes.find("other@example.com"), None);
        assert_eq!(mailboxes.refresh, Duration::from_secs(300));
        assert_eq!(Mailboxes::none(FLOOR).find("dev@example.com"), None);
    }

    #[test]
    fn refuses_malformed_lists() {
        assert_eq!(
            parse(ListAnswer {
                salt: "short".into(),
                hashes: Vec::new(),
                refresh_seconds: 300,
                plugins: Vec::new(),
                restricted: None,
            }),
            Err(ListError::Salt)
        );
        assert_eq!(
            parse(list(vec!["zz".repeat(32)], 300)),
            Err(ListError::Hash)
        );
        assert_eq!(
            parse(list(vec![SALT.into(); MAX_HASHES + 1], 300)),
            Err(ListError::TooLong)
        );
    }

    fn listed(mailboxes: &Mailboxes) -> &Restricted {
        match mailboxes.restricted() {
            CopyList::Listed(restricted) => restricted,
            other => panic!("not listed: {other:?}"),
        }
    }

    #[test]
    fn reads_the_seats_this_user_may_not_copy_when_the_server_says() {
        let older = serde_json::json!({"salt": SALT, "hashes": [], "refreshSeconds": 300});
        let answer: ListAnswer = serde_json::from_value(older).unwrap();
        assert_eq!(parse(answer).unwrap().restricted(), &CopyList::Absent);
        assert_eq!(Mailboxes::none(FLOOR).restricted(), &CopyList::Unknown);

        let quiet = hash(SALT, "quiet@example.com").to_ascii_uppercase();
        let newer = serde_json::json!({"salt": SALT.to_ascii_uppercase(), "hashes": [],
            "refreshSeconds": 300, "restricted": [quiet]});
        let answer: ListAnswer = serde_json::from_value(newer).unwrap();
        let mailboxes = parse(answer).unwrap();
        let restricted = listed(&mailboxes);
        assert!(
            restricted.contains(" Quiet@Example.com"),
            "not monitored, still a seat"
        );
        assert!(!restricted.contains("other@example.com"));
        assert_eq!(mailboxes.find("quiet@example.com"), None, "not reported");

        let whitelisted = serde_json::json!({"salt": SALT, "hashes": [hash(SALT, "seat@example.com")],
            "refreshSeconds": 300, "restricted": []});
        let answer: ListAnswer = serde_json::from_value(whitelisted).unwrap();
        let mailboxes = parse(answer).unwrap();
        assert!(!listed(&mailboxes).contains("seat@example.com"));
        assert!(mailboxes.find("seat@example.com").is_some());
    }

    #[test]
    fn a_bad_restricted_leaves_the_rest_of_the_list_and_the_last_one() {
        let seat = hash(SALT, "seat@example.com");
        let long: Vec<String> = vec![SALT.into(); MAX_HASHES + 1];
        for bad in [
            serde_json::json!(null),
            serde_json::json!("seat"),
            serde_json::json!({"hashes": [seat.clone()]}),
            serde_json::json!([7]),
            serde_json::json!([seat.clone(), "zz".repeat(32)]),
            serde_json::json!(long),
        ] {
            let answer = serde_json::json!({"salt": SALT, "hashes": [seat.clone()],
                "refreshSeconds": 300, "restricted": bad.clone()});
            let answer: ListAnswer = serde_json::from_value(answer).unwrap();
            let mailboxes = parse(answer).unwrap();
            assert_eq!(mailboxes.restricted(), &CopyList::Unknown, "{bad}");
            assert!(
                mailboxes.find("seat@example.com").is_some(),
                "still monitored"
            );
            assert_eq!(mailboxes.refresh, Duration::from_secs(300));
        }
    }

    #[test]
    fn says_what_replaces_the_last_list_of_seats_not_to_copy() {
        let seat = hash(SALT, "seat@example.com");
        let answer = |restricted: Option<serde_json::Value>| {
            let mut answer = serde_json::json!({"salt": SALT, "hashes": [], "refreshSeconds": 300});
            if let Some(restricted) = restricted {
                answer["restricted"] = restricted;
            }
            parse(serde_json::from_value(answer).unwrap())
                .unwrap()
                .copy_restrictions()
        };
        let listed = answer(Some(serde_json::json!([seat]))).unwrap();
        assert!(listed.contains("seat@example.com"));
        let older = answer(None).unwrap();
        assert!(
            !older.contains("seat@example.com"),
            "an older server restricts nothing"
        );
        assert_eq!(older, Restricted::new(SALT.into(), BTreeSet::new()));
        assert_eq!(answer(Some(serde_json::json!("junk"))), None, "kept");
        assert_eq!(Mailboxes::none(FLOOR).copy_restrictions(), None, "kept");
    }

    #[test]
    fn keeps_the_refresh_within_bounds() {
        let quick = parse(list(Vec::new(), 1)).unwrap();
        assert_eq!(quick.refresh, FLOOR);
        let slow = parse(list(Vec::new(), 86_400)).unwrap();
        assert_eq!(slow.refresh, MAX_REFRESH);
        assert_eq!(slow.find("dev@example.com"), None);
    }

    #[test]
    fn reads_lists_with_and_without_plugins() {
        let older = serde_json::json!({"salt": SALT, "hashes": [], "refreshSeconds": 300});
        let answer: ListAnswer = serde_json::from_value(older).unwrap();
        let mailboxes = parse(answer).unwrap();
        assert!(mailboxes.plugins_for("dev@example.com").is_empty());

        let key = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
        let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
        let seat = hash(SALT, "dev@example.com");
        let other = hash(SALT, "other@example.com");
        let document = |name: &str, hashes: Vec<String>| {
            let payload = plugins::document_testing::payload(
                uuid::Uuid::new_v4(),
                name,
                name.as_bytes(),
                hashes,
            );
            plugins::document_testing::sign(&payload, keys.ids()[0], &key)
        };
        let newer = serde_json::json!({
            "salt": SALT,
            "hashes": [seat, other],
            "refreshSeconds": 300,
            "plugins": [
                document("first", vec![seat.clone(), other.clone()]),
                document("theirs", vec![other.clone()]),
                "junk",
                document("second", vec![seat.to_ascii_uppercase()]),
            ],
        });
        let answer: ListAnswer = serde_json::from_value(newer).unwrap();
        let mailboxes = Mailboxes::parse(answer, FLOOR, &keys).unwrap();
        let names = |email: &str| {
            mailboxes
                .plugins_for(email)
                .into_iter()
                .map(|plugin| plugin.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(" Dev@Example.com"), ["first", "second"]);
        assert_eq!(names("other@example.com"), ["first", "theirs"]);
        assert!(names("nobody@example.com").is_empty());
        assert_eq!(mailboxes.packages().len(), 3);
        assert!(!mailboxes.may_remove(), "it skipped a document");
    }

    #[test]
    fn removes_only_with_a_list_whose_documents_all_verify() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
        let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
        let seat = hash(SALT, "dev@example.com");
        let document = |name: &str, issued_at: jiff::Timestamp| {
            let mut payload = plugins::document_testing::payload(
                uuid::Uuid::new_v4(),
                name,
                name.as_bytes(),
                vec![seat.clone()],
            );
            payload.issued_at = issued_at;
            plugins::document_testing::sign(&payload, keys.ids()[0], &key)
        };
        let now = jiff::Timestamp::now();
        let parse = |documents: Vec<Value>| {
            let answer = ListAnswer {
                plugins: documents,
                ..list(vec![seat.clone()], 300)
            };
            Mailboxes::parse(answer, FLOOR, &keys).unwrap()
        };

        let whole = parse(vec![document("kept", now)]);
        assert!(whole.may_remove());
        assert!(parse(Vec::new()).may_remove());
        assert!(Mailboxes::none(FLOOR).may_remove());

        // A clock a day off makes the server's documents look stale.
        let stale = now - jiff::SignedDuration::from_hours(25);
        let skewed = parse(vec![document("kept", now), document("old", stale)]);
        assert!(!skewed.may_remove());
        let names: Vec<String> = skewed
            .plugins_for("dev@example.com")
            .into_iter()
            .map(|plugin| plugin.name)
            .collect();
        assert_eq!(names, ["kept"], "the valid one is still installed");
        assert!(!parse(vec![serde_json::json!("junk")]).may_remove());
    }

    #[test]
    fn gives_one_seat_at_most_one_receivers_plugins() {
        let key = ed25519_dalek::SigningKey::from_bytes(&[3; 32]);
        let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
        let seat = hash(SALT, "dev@example.com");
        let documents: Vec<Value> = (0..plugins::MAX_PER_SEAT + 2)
            .map(|index| {
                let name = format!("p{index}");
                let payload = plugins::document_testing::payload(
                    uuid::Uuid::new_v4(),
                    &name,
                    name.as_bytes(),
                    vec![seat.clone()],
                );
                plugins::document_testing::sign(&payload, keys.ids()[0], &key)
            })
            .collect();
        let answer = ListAnswer {
            plugins: documents,
            ..list(vec![seat], 300)
        };
        let mailboxes = Mailboxes::parse(answer, FLOOR, &keys).unwrap();
        let names: Vec<String> = mailboxes
            .plugins_for("dev@example.com")
            .into_iter()
            .map(|plugin| plugin.name)
            .collect();
        assert_eq!(names, ["p0", "p1", "p2", "p3", "p4", "p5", "p6", "p7"]);
    }
}
