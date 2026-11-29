use super::*;

#[test]
fn receipt_requires_the_matching_account_nonce_and_format() {
    let value = serde_json::json!({"v":1,"event":"rekey_complete","profile_crypto":1,"format":1,"account":"aa","nonce":"bb","stores":2,"values":4});
    let receipt = || serde_json::from_value::<Receipt>(value.clone()).unwrap();
    assert_eq!(
        receipt().validate("aa", "bb").unwrap(),
        BrowserLeftOut::default()
    );
    assert!(receipt().validate("aa", "other").is_err());
    assert!(receipt().validate("other", "bb").is_err());
    for field in ["v", "profile_crypto", "format"] {
        let mut invalid = value.clone();
        invalid[field] = serde_json::json!(0);
        assert!(
            serde_json::from_value::<Receipt>(invalid)
                .unwrap()
                .validate("aa", "bb")
                .is_err()
        );
    }
    let mut invalid = value;
    invalid["key"] = serde_json::json!("must not appear");
    assert!(serde_json::from_value::<Receipt>(invalid).is_err());
}

#[test]
fn receipt_names_left_out_sign_ins_only_in_the_reviewed_shape() {
    let value = serde_json::json!({"v":1,"event":"rekey_complete","profile_crypto":1,"format":1,"account":"aa","nonce":"bb","stores":2,"values":4,
        "left_out":{"kinds":["chrome_sign_in","device_session"],"sites":["google.com","youtube.com"]}});
    let left_out = serde_json::from_value::<Receipt>(value.clone())
        .unwrap()
        .validate("aa", "bb")
        .unwrap();
    assert_eq!(left_out.kinds, ["chrome_sign_in", "device_session"]);
    assert_eq!(left_out.sites, ["google.com", "youtube.com"]);
    let too_many: Vec<String> = (0..65).map(|n| format!("s{n:02}.example")).collect();
    for left_out in [
        serde_json::json!({"kinds":[],"sites":[]}),
        serde_json::json!({"kinds":["keychain"],"sites":[]}),
        serde_json::json!({"kinds":["passkeys","device_session"],"sites":[]}),
        serde_json::json!({"kinds":["passkeys"],"sites":["Google.com"]}),
        serde_json::json!({"kinds":["passkeys"],"sites":["a b"]}),
        serde_json::json!({"kinds":["passkeys"],"sites":["b.com","a.com"]}),
        serde_json::json!({"kinds":["passkeys"],"sites":too_many}),
    ] {
        let mut invalid = value.clone();
        invalid["left_out"] = left_out;
        assert!(
            serde_json::from_value::<Receipt>(invalid)
                .unwrap()
                .validate("aa", "bb")
                .is_err()
        );
    }
    let mut invalid = value;
    invalid["left_out"]["note"] = serde_json::json!("x");
    assert!(serde_json::from_value::<Receipt>(invalid).is_err());
}

const ACCOUNT: &str = "aa";
const NONCE: &str = "bb";
const CONFIGURATION: &[u8] = br#"{"v":1,"op":"configure"}"#;

fn ready_frame() -> serde_json::Value {
    serde_json::json!({"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":1,"format":1})
}

fn receipt_frame() -> serde_json::Value {
    serde_json::json!({"v":1,"event":"rekey_complete","profile_crypto":1,"format":1,"account":ACCOUNT,"nonce":NONCE,"stores":2,"values":4})
}

/// Plays the core's side of the conversation, then ends the stream as an exiting core does.
async fn converse(frames: Vec<Vec<u8>>) -> io::Result<BrowserLeftOut> {
    let (mut daemon, mut core) = tokio::io::duplex(1024 * 1024);
    let playing = tokio::spawn(async move {
        let configuration = control::read_bytes(&mut core).await.unwrap();
        assert_eq!(configuration, CONFIGURATION);
        for frame in frames {
            control::write(&mut core, &frame).await.unwrap();
        }
    });
    let result = exchange(&mut daemon, CONFIGURATION, 1, ACCOUNT, NONCE).await;
    playing.await.unwrap();
    result
}

fn encoded(frame: serde_json::Value) -> Vec<u8> {
    serde_json::to_vec(&frame).unwrap()
}

#[tokio::test]
async fn a_conversion_needs_ready_then_receipt_then_end_of_stream() {
    converse(vec![encoded(ready_frame()), encoded(receipt_frame())])
        .await
        .unwrap();
}

#[tokio::test]
async fn frames_after_the_receipt_are_refused() {
    let result = converse(vec![
        encoded(ready_frame()),
        encoded(receipt_frame()),
        encoded(receipt_frame()),
    ])
    .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_core_that_ends_early_never_counts_as_finished() {
    assert!(converse(Vec::new()).await.is_err());
    assert!(converse(vec![encoded(ready_frame())]).await.is_err());
}

#[tokio::test]
async fn a_receipt_before_acknowledged_keys_is_refused() {
    let result = converse(vec![encoded(receipt_frame()), encoded(ready_frame())]).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_receipt_for_another_conversion_is_refused() {
    for (field, value) in [("nonce", "other"), ("account", "other")] {
        let mut receipt = receipt_frame();
        receipt[field] = serde_json::json!(value);
        let result = converse(vec![encoded(ready_frame()), encoded(receipt)]).await;
        assert!(result.is_err(), "{field}");
    }
}

#[tokio::test]
async fn native_refusals_keep_their_class_at_either_step() {
    let refusal =
        encoded(serde_json::json!({"v":1,"event":"profile_error","error":"device_bound_data"}));
    let early = converse(vec![refusal.clone()]).await.unwrap_err();
    assert_eq!(early.kind(), io::ErrorKind::Unsupported);
    let late = converse(vec![encoded(ready_frame()), refusal])
        .await
        .unwrap_err();
    assert_eq!(late.kind(), io::ErrorKind::Unsupported);
}

#[tokio::test]
async fn the_placeholder_network_channel_must_stay_silent() {
    use tokio::io::AsyncWriteExt;

    let (mut silent, client) = cm_platform::private_pipe().await.unwrap();
    drop(client);
    require_unused(&mut silent).await.unwrap();

    let (mut noisy, mut core) = tokio::io::duplex(16);
    core.write_all(b"x").await.unwrap();
    drop(core);
    assert!(require_unused(&mut noisy).await.is_err());
}

#[test]
fn profile_failures_are_classified_without_echoing_native_details() {
    for (code, expected) in [
        ("device_bound_data", io::ErrorKind::Unsupported),
        ("unsupported_sync_encryption", io::ErrorKind::Unsupported),
        ("profile_version_unsupported", io::ErrorKind::Unsupported),
        ("encryption_unavailable", io::ErrorKind::PermissionDenied),
        ("profile_key_mismatch", io::ErrorKind::InvalidData),
        (
            "unexpected secret from a broken core",
            io::ErrorKind::InvalidData,
        ),
    ] {
        let frame = serde_json::json!({"v":1,"event":"profile_error","error":code});
        let error = reject_profile_error(&frame).unwrap_err();
        assert_eq!(error.kind(), expected);
        assert!(!error.to_string().contains(code));
    }
}

#[test]
fn profile_errors_are_logged_only_as_fixed_codes() {
    use std::io::Write;
    use std::sync::Mutex;

    #[derive(Clone)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let log = Log(Arc::default());
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .without_time()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, || {
        let known = serde_json::json!({"v":1,"event":"profile_error","error":"device_bound_data","payload":"SECRET-PAYLOAD"});
        assert_eq!(
            reject_profile_error(&known).unwrap_err().kind(),
            io::ErrorKind::Unsupported
        );
        let unknown = serde_json::json!({"v":1,"event":"profile_error","error":"SECRET-ERROR"});
        assert_eq!(
            reject_profile_error(&unknown).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(
            reject_profile_error(
                &serde_json::json!({"v":1,"event":"encryption_ready","payload":"SECRET-OTHER"})
            )
            .is_ok()
        );
    });
    let output = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    assert!(output.contains("device_bound_data"));
    assert!(output.contains("unknown_profile_error"));
    assert!(!output.contains("SECRET") && !output.contains("payload"));
    assert_eq!(output.lines().count(), 2);
}

#[test]
fn only_an_unsafe_profile_refusal_asks_for_the_repeated_check() {
    let refusal = |code: &str| {
        reject_profile_error(&serde_json::json!({"v":1,"event":"profile_error","error":code}))
            .unwrap_err()
    };
    assert!(is_unsafe_profile(&refusal("unsafe_profile")));
    for code in ["unsafe_database", "profile_key_mismatch", "unsafe_profile "] {
        assert!(!is_unsafe_profile(&refusal(code)), "{code}");
    }
    assert!(!is_unsafe_profile(&io::Error::other("unsafe_profile")));
    assert_eq!(
        refusal("unsafe_profile").to_string(),
        "the browser profile could not be copied completely"
    );
}
