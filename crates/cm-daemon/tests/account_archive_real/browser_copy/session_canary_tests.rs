use super::*;

#[test]
fn archive_canary_requires_the_archived_key_and_cannot_be_omitted() {
    use base64::Engine;

    let id = InstanceId::generate();
    let cipher = Aes256Gcm::new_from_slice(&[5; 32]).unwrap();
    let iv = [9_u8; 12];
    let encrypted = cipher
        .encrypt(
            &Nonce::from(iv),
            format!("CM_ARCHIVE_LOCAL_STATE_CANARY:{NONCE}").as_bytes(),
        )
        .unwrap();
    let encoded = base64::engine::general_purpose::STANDARD
        .encode([b"cm1".as_slice(), &iv, &encrypted].concat());
    let mut state = json!({"sync":{"encryption_bootstrap_token_per_account":{}}});
    state["sync"]["encryption_bootstrap_token_per_account"]
        [format!("cm_archive_fixture_{NONCE}")] = encoded.into();
    let session = encoded_session();
    let (manifest, payload) = archive(
        id,
        5,
        &[
            ("browser/Local State", serde_json::to_vec(&state).unwrap()),
            (
                "browser/Default/Sessions_Encrypted/Session_1",
                session.clone(),
            ),
        ],
    );
    let proof = session_archive::decode(
        &mut Cursor::new(wire(&manifest, &payload)),
        id,
        URL,
        NONCE,
        true,
    )
    .unwrap();
    assert!(proof.canary.is_some());
    assert_eq!(proof.files.len(), 1);
    let mut wrong_key = manifest.clone();
    wrong_key["browser"]["key"] = json!(vec![6; 32]);
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&wrong_key, &payload)),
            id,
            URL,
            NONCE,
            true
        )
        .is_err()
    );
    let (missing, payload) = archive(
        id,
        5,
        &[("browser/Default/Sessions_Encrypted/Session_1", session)],
    );
    assert!(
        session_archive::decode(
            &mut Cursor::new(wire(&missing, &payload)),
            id,
            URL,
            NONCE,
            true
        )
        .is_err()
    );
}

fn encoded_session() -> Vec<u8> {
    encoded(5, 5, 6, &[command()])
}
