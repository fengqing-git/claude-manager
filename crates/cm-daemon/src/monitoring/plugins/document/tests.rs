use ed25519_dalek::SigningKey;
use serde_json::json;

use super::testing::{payload, sign};
use super::*;

const HASH: &str = "9bcdd9c19da4f458dcead9fae8864c76280bcb8a29000584515b85cbe46b3a96";

struct Server {
    key: SigningKey,
    key_id: String,
    keys: SigningKeys,
}

fn server() -> Server {
    let key = SigningKey::from_bytes(&[7; 32]);
    let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
    Server {
        key_id: keys.ids()[0].to_owned(),
        keys,
        key,
    }
}

fn good(server: &Server, name: &str) -> (Uuid, Value) {
    let id = Uuid::new_v4();
    let document = payload(id, name, b"zip bytes", vec![HASH.to_ascii_uppercase()]);
    (id, sign(&document, &server.key_id, &server.key))
}

#[test]
fn reads_documents_the_server_signed() {
    let server = server();
    let (first, one) = good(&server, "cm-report");
    let (second, two) = good(&server, "other_1.2");
    let verified = verify(vec![one, two], &server.keys, Timestamp::now());
    assert!(verified.is_whole);
    let plugins = verified.plugins;
    assert_eq!(
        plugins.iter().map(|plugin| plugin.id).collect::<Vec<_>>(),
        [first, second]
    );
    assert_eq!(plugins[0].name, "cm-report");
    assert_eq!(plugins[0].size, 9);
    assert!(plugins[0].is_for(HASH), "hashes are compared in lowercase");
    assert!(!plugins[0].is_for(&"0".repeat(64)));
}

#[test]
fn skips_a_document_with_a_bad_signature_and_keeps_the_rest() {
    let server = server();
    let (kept, document) = good(&server, "cm-report");
    let forger = SigningKey::from_bytes(&[8; 32]);
    let forged = sign(
        &payload(Uuid::new_v4(), "evil", b"x", vec![HASH.into()]),
        &server.key_id,
        &forger,
    );
    let mut tampered = good(&server, "tampered").1;
    let mut changed = payload(Uuid::new_v4(), "tampered", b"other", vec![HASH.into()]);
    changed.size = 5;
    tampered["payload"] = sign(&changed, &server.key_id, &server.key)["payload"].clone();
    let unknown_key = {
        let mut document = good(&server, "unknown").1;
        document["keyId"] = json!("0000000000000000");
        document
    };
    let verified = verify(
        vec![forged, tampered, unknown_key, json!("junk"), document],
        &server.keys,
        Timestamp::now(),
    );
    assert_eq!(
        verified
            .plugins
            .iter()
            .map(|plugin| plugin.id)
            .collect::<Vec<_>>(),
        [kept]
    );
    assert!(
        !verified.is_whole,
        "the list may not remove what it skipped"
    );
}

#[test]
fn a_list_with_every_document_skipped_or_none_at_all() {
    let server = server();
    let mut ahead = payload(Uuid::new_v4(), "ahead", b"x", vec![HASH.into()]);
    ahead.issued_at = Timestamp::now() + SignedDuration::from_hours(2);
    let skewed = verify(
        vec![sign(&ahead, &server.key_id, &server.key)],
        &server.keys,
        Timestamp::now(),
    );
    assert!(skewed.plugins.is_empty());
    assert!(!skewed.is_whole);

    let empty = verify(Vec::new(), &server.keys, Timestamp::now());
    assert!(empty.plugins.is_empty());
    assert!(empty.is_whole);

    let many: Vec<Value> = (0..=MAX_DOCUMENTS)
        .map(|index| good(&server, &format!("p{index}")).1)
        .collect();
    let read = verify(many, &server.keys, Timestamp::now());
    assert_eq!(read.plugins.len(), MAX_DOCUMENTS);
    assert!(!read.is_whole, "the ones past the limit were not read");
}

#[test]
fn refuses_other_kinds_and_versions() {
    let server = server();
    let mut ticket = payload(Uuid::new_v4(), "cm-report", b"x", vec![HASH.into()]);
    ticket.typ = "manifest".into();
    assert!(matches!(
        open(
            sign(&ticket, &server.key_id, &server.key),
            &server.keys,
            Timestamp::now()
        ),
        Err(Rejected::Signed(SignedError::Kind(_)))
    ));
    let mut later = payload(Uuid::new_v4(), "cm-report", b"x", vec![HASH.into()]);
    later.v = 2;
    assert_eq!(
        open(
            sign(&later, &server.key_id, &server.key),
            &server.keys,
            Timestamp::now()
        ),
        Err(Rejected::Signed(SignedError::Version(2)))
    );
}

#[test]
fn refuses_payloads_that_break_a_rule() {
    let server = server();
    let check = |change: &dyn Fn(&mut MonitorPluginPayload)| {
        let mut document = payload(Uuid::new_v4(), "cm-report", b"x", vec![HASH.into()]);
        change(&mut document);
        open(
            sign(&document, &server.key_id, &server.key),
            &server.keys,
            Timestamp::now(),
        )
    };
    for name in [
        "",
        "-lead",
        ".hidden",
        "Upper",
        "has space",
        "ü",
        &"a".repeat(65),
    ] {
        assert_eq!(
            check(&|document| document.name = name.to_owned()),
            Err(Rejected::Name),
            "{name:?}"
        );
    }
    assert!(check(&|document| document.name = "a".repeat(64)).is_ok());
    assert_eq!(
        check(&|document| document.sha256 = "ab".into()),
        Err(Rejected::Sha256)
    );
    assert_eq!(
        check(&|document| document.sha256 = "zz".repeat(32)),
        Err(Rejected::Sha256)
    );
    assert_eq!(check(&|document| document.size = 0), Err(Rejected::Size));
    assert_eq!(
        check(&|document| document.size = package::MAX_SIZE + 1),
        Err(Rejected::Size)
    );
    assert!(check(&|document| document.size = package::MAX_SIZE).is_ok());
    assert_eq!(
        check(&|document| document.hashes = vec!["nope".into()]),
        Err(Rejected::Hash)
    );
    assert_eq!(
        check(&|document| document.hashes = vec![HASH.into(); MAX_HASHES + 1]),
        Err(Rejected::TooManyHashes)
    );
    let bad_id = {
        let document = payload(Uuid::new_v4(), "cm-report", b"x", vec![HASH.into()]);
        let mut value = serde_json::to_value(&document).unwrap();
        value["id"] = json!("not-a-uuid");
        let bytes = serde_json::to_vec(&value).unwrap();
        let signed = sign_bytes(&bytes, &server);
        open(signed, &server.keys, Timestamp::now())
    };
    assert_eq!(bad_id, Err(Rejected::Signed(SignedError::Malformed)));
}

#[test]
fn refuses_documents_issued_outside_a_day_before_to_an_hour_after_now() {
    let server = server();
    let now = Timestamp::now();
    let at = |offset: SignedDuration| {
        let mut document = payload(Uuid::new_v4(), "cm-report", b"x", vec![HASH.into()]);
        document.issued_at = now + offset;
        open(
            sign(&document, &server.key_id, &server.key),
            &server.keys,
            now,
        )
    };
    let minute = SignedDuration::from_mins(1);
    assert_eq!(at(-MAX_AGE - minute), Err(Rejected::Stale));
    assert!(at(-MAX_AGE + minute).is_ok());
    assert!(at(SignedDuration::ZERO).is_ok());
    assert!(at(MAX_AHEAD - minute).is_ok());
    assert_eq!(at(MAX_AHEAD + minute), Err(Rejected::Ahead));

    let mut old = payload(Uuid::new_v4(), "old", b"x", vec![HASH.into()]);
    old.issued_at = now - SignedDuration::from_hours(48);
    let (kept, fresh) = good(&server, "fresh");
    let verified = verify(
        vec![sign(&old, &server.key_id, &server.key), fresh],
        &server.keys,
        now,
    );
    assert_eq!(
        verified
            .plugins
            .iter()
            .map(|plugin| plugin.id)
            .collect::<Vec<_>>(),
        [kept],
        "the old one is skipped alone"
    );
    assert!(!verified.is_whole);
}

#[test]
fn keeps_the_first_of_two_documents_with_one_id() {
    let server = server();
    let id = Uuid::new_v4();
    let first = sign(
        &payload(id, "first", b"1", vec![HASH.into()]),
        &server.key_id,
        &server.key,
    );
    let second = sign(
        &payload(id, "second", b"2", vec![HASH.into()]),
        &server.key_id,
        &server.key,
    );
    let verified = verify(vec![first, second], &server.keys, Timestamp::now());
    assert_eq!(verified.plugins.len(), 1);
    assert_eq!(verified.plugins[0].name, "first");
    assert!(!verified.is_whole);
}

fn sign_bytes(bytes: &[u8], server: &Server) -> Value {
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use ed25519_dalek::Signer;
    json!({
        "payload": URL_SAFE_NO_PAD.encode(bytes),
        "signature": URL_SAFE_NO_PAD.encode(server.key.sign(bytes).to_bytes()),
        "keyId": server.key_id,
    })
}
