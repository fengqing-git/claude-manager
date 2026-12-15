use ed25519_dalek::SigningKey;

use super::*;

fn plugin() -> MonitorPluginPayload {
    MonitorPluginPayload {
        v: VERSION,
        typ: "monitorPlugin".into(),
        id: uuid::Uuid::nil(),
        name: "receiver".into(),
        sha256: "00".repeat(32),
        size: 1,
        hashes: vec!["a".into()],
        issued_at: Timestamp::now(),
    }
}

#[test]
fn opens_only_what_the_trusted_key_signed() {
    let key = SigningKey::from_bytes(&[9; 32]);
    let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
    let id = keys.ids()[0].to_owned();
    let signed = Signed::sign(&plugin(), &id, &key);
    assert_eq!(
        signed.open::<MonitorPluginPayload>(&keys).unwrap(),
        plugin_like(&signed)
    );

    let mut tampered = signed.clone();
    let mut changed = plugin_like(&signed);
    changed.hashes.push("b".into());
    tampered.payload = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&changed).unwrap());
    assert_eq!(
        tampered.open::<MonitorPluginPayload>(&keys),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );

    let other = SigningKey::from_bytes(&[8; 32]);
    let forged = Signed::sign(&changed, &id, &other);
    assert!(forged.open::<MonitorPluginPayload>(&keys).is_err());
    let unknown = Signed {
        key_id: "other".into(),
        ..signed.clone()
    };
    assert_eq!(
        unknown.open::<MonitorPluginPayload>(&keys),
        Err(SignedError::Signature(SignatureError::UnknownKey))
    );
    let garbage = Signed {
        payload: "%%%".into(),
        ..signed
    };
    assert_eq!(
        garbage.open::<MonitorPluginPayload>(&keys),
        Err(SignedError::Malformed)
    );
}

#[test]
fn refuses_other_versions_and_kinds() {
    let key = SigningKey::from_bytes(&[9; 32]);
    let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
    let id = keys.ids()[0].to_owned();
    let mut payload = plugin();
    payload.v = 2;
    let signed = Signed::sign(&payload, &id, &key);
    assert_eq!(
        signed.open::<MonitorPluginPayload>(&keys),
        Err(SignedError::Version(2))
    );
    // A pass an older server signs is no other kind of document.
    let mut payload = plugin();
    payload.typ = "ticket".into();
    let signed = Signed::sign(&payload, &id, &key);
    assert_eq!(
        signed.open::<MonitorPluginPayload>(&keys),
        Err(SignedError::Kind("ticket".into()))
    );
}

fn plugin_like(signed: &Signed) -> MonitorPluginPayload {
    serde_json::from_slice(&decode(&signed.payload).unwrap()).unwrap()
}

#[test]
fn store_documents_are_read_strictly() {
    let key = SigningKey::from_bytes(&[7; 32]);
    let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
    let id = keys.ids()[0].to_owned();
    // One byte past a multiple of three, so the last character of the payload has four bits
    // to spare, which must be zero.
    let mut json = serde_json::to_vec(&plugin()).unwrap();
    while json.len() % 3 != 1 {
        json.push(b' ');
    }
    let signed = Signed::sign_prefixed(&json, STORE_PACKAGE_PREFIX, &id, &key);
    let opened: MonitorPluginPayload = signed.open_store_package(&keys).unwrap();
    assert_eq!(opened.name, "receiver");
    // The same bytes signed without the prefix, or opened without it, are refused.
    let bare = Signed::sign(
        &serde_json::from_slice::<serde_json::Value>(&json).unwrap(),
        &id,
        &key,
    );
    assert_eq!(
        bare.open_store_package::<MonitorPluginPayload>(&keys),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );
    assert_eq!(
        signed.open::<MonitorPluginPayload>(&keys),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );

    let padded = Signed {
        payload: format!("{}=", signed.payload),
        ..signed.clone()
    };
    let standard = Signed {
        payload: URL_SAFE.encode(&json).replace('-', "+"),
        ..signed.clone()
    };
    let short = Signed {
        signature: URL_SAFE_NO_PAD.encode([0; 63]),
        ..signed.clone()
    };
    for broken in [padded, short] {
        assert_eq!(
            broken.open_store_package::<MonitorPluginPayload>(&keys),
            Err(SignedError::Malformed)
        );
    }
    assert!(
        standard
            .open_store_package::<MonitorPluginPayload>(&keys)
            .is_err()
    );
    let mut stray = signed.payload.clone().into_bytes();
    let last = stray.pop().unwrap();
    let alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let at = alphabet.iter().position(|c| *c == last).unwrap();
    assert_eq!(at % 16, 0, "canonical");
    stray.push(alphabet[at | 1]);
    let stray = Signed {
        payload: String::from_utf8(stray).unwrap(),
        ..signed.clone()
    };
    assert_eq!(
        stray.open_store_package::<MonitorPluginPayload>(&keys),
        Err(SignedError::Malformed)
    );

    // Too long is refused before anything is decoded, even when nothing else is wrong.
    let long = Signed {
        payload: "A".repeat(MAX_STORE_PACKAGE_CHARS + 1),
        ..signed.clone()
    };
    assert_eq!(
        long.open_store_package::<MonitorPluginPayload>(&keys),
        Err(SignedError::Malformed)
    );
    let stranger = Signed {
        key_id: "0000000000000000".into(),
        ..signed
    };
    assert_eq!(
        stranger.open_store_package::<MonitorPluginPayload>(&keys),
        Err(SignedError::Signature(SignatureError::UnknownKey))
    );
}
