use std::time::Duration;

use serde_json::Value;
use tokio::io::AsyncRead;

use crate::browser::control;

pub(super) fn record(frame: &Value) -> Option<&'static str> {
    if frame["v"] != 1 || frame["event"] != "profile_error" {
        return None;
    }
    let code = match frame["error"].as_str() {
        Some("unsafe_profile") => "unsafe_profile",
        Some("profile_version_unsupported") => "profile_version_unsupported",
        Some("account_key_required") => "account_key_required",
        Some("control_closed") => "control_closed",
        Some("encryption_unavailable") => "encryption_unavailable",
        Some("preference_identity_unavailable") => "preference_identity_unavailable",
        Some("profile_key_mismatch") => "profile_key_mismatch",
        Some("profile_marker_missing") => "profile_marker_missing",
        Some("profile_limit") => "profile_limit",
        Some("marker_write_failed") => "marker_write_failed",
        Some("marker_verify_failed") => "marker_verify_failed",
        Some("preferences_invalid") => "preferences_invalid",
        Some("preferences_write_failed") => "preferences_write_failed",
        Some("preferences_depth") => "preferences_depth",
        Some("unsupported_preferences_encryption") => "unsupported_preferences_encryption",
        Some("preferences_decrypt_failed") => "preferences_decrypt_failed",
        Some("unsupported_encrypted_preference") => "unsupported_encrypted_preference",
        Some("preferences_hash_shape") => "preferences_hash_shape",
        Some("preferences_super_hash") => "preferences_super_hash",
        Some("preferences_hash_mismatch") => "preferences_hash_mismatch",
        Some("preferences_hash_failed") => "preferences_hash_failed",
        Some("session_invalid") => "session_invalid",
        Some("session_format_unsupported") => "session_format_unsupported",
        Some("session_truncated") => "session_truncated",
        Some("session_decrypt_failed") => "session_decrypt_failed",
        Some("session_limit") => "session_limit",
        Some("session_write_failed") => "session_write_failed",
        Some("profile_read_failed") => "profile_read_failed",
        Some("device_bound_data") => "device_bound_data",
        Some("file_decrypt_failed") => "file_decrypt_failed",
        Some("unsupported_database_table") => "unsupported_database_table",
        Some("database_limit") => "database_limit",
        Some("unsupported_encrypted_column") => "unsupported_encrypted_column",
        Some("database_identifier") => "database_identifier",
        Some("decrypt_failed") => "decrypt_failed",
        Some("database_write_failed") => "database_write_failed",
        Some("database_read_failed") => "database_read_failed",
        Some("cookie_schema") => "cookie_schema",
        Some("cookie_invalid") => "cookie_invalid",
        Some("cookie_domain_hash") => "cookie_domain_hash",
        Some("encrypt_failed") => "encrypt_failed",
        Some("unsafe_database") => "unsafe_database",
        Some("database_open_failed") => "database_open_failed",
        Some("database_busy") => "database_busy",
        Some("database_schema") => "database_schema",
        Some("unsupported_database_schema") => "unsupported_database_schema",
        Some("database_version_unsupported") => "database_version_unsupported",
        Some("database_commit_failed") => "database_commit_failed",
        Some("sync_encryptor_missing") => "sync_encryptor_missing",
        Some("unsafe_sync_database") => "unsafe_sync_database",
        Some("unsafe_sync_manifest") => "unsafe_sync_manifest",
        Some("sync_worker_unavailable") => "sync_worker_unavailable",
        Some("sync_database_open_failed") => "sync_database_open_failed",
        Some("sync_database_limit") => "sync_database_limit",
        Some("unsupported_sync_encryption") => "unsupported_sync_encryption",
        Some("sync_decrypt_failed") => "sync_decrypt_failed",
        Some("sync_write_failed") => "sync_write_failed",
        Some("sync_database_failed") => "sync_database_failed",
        Some("device_bound_remove_failed") => "device_bound_remove_failed",
        _ => "unknown_profile_error",
    };
    tracing::warn!(
        target: "cm_browser_profile_diagnostic",
        code,
        "native browser profile rejected"
    );
    Some(code)
}

pub(super) async fn after_failure(reader: &mut (impl AsyncRead + Unpin)) -> Option<&'static str> {
    // A native exit can cancel startup before its final control frame is consumed.
    tokio::time::timeout(Duration::from_millis(250), async {
        for _ in 0..2 {
            let frame = control::read(reader).await.ok()?;
            if let Some(code) = record(&frame) {
                return Some(code);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

#[cfg(test)]
mod tests {
    use std::io::{self, Write};
    use std::sync::{Arc, Mutex};

    use serde_json::json;
    use tokio_util::sync::CancellationToken;

    use super::*;

    #[derive(Clone)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn profile_error_logging_keeps_only_fixed_codes() {
        let buffer = Buffer(Arc::default());
        let writer = buffer.clone();
        let subscriber = tracing_subscriber::fmt()
            .without_time()
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            assert_eq!(
                record(&json!({"v":1,"event":"ready","key":"private-key"})),
                None
            );
            assert_eq!(
                record(
                    &json!({"v":1,"event":"profile_error","error":"private-secret","key":"private-key"})
                ),
                Some("unknown_profile_error")
            );
            assert_eq!(
                record(
                    &json!({"v":1,"event":"profile_error","error":"profile_marker_missing","payload":"private-payload"})
                ),
                Some("profile_marker_missing")
            );
        });
        let log = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        assert!(log.contains("unknown_profile_error") && log.contains("profile_marker_missing"));
        assert!(!log.contains("private-") && !log.contains("payload"));
    }

    #[tokio::test]
    async fn cancellation_does_not_hide_pending_profile_error() {
        let (mut peer, mut reader) = tokio::io::duplex(4096);
        control::write(&mut peer, br#"{"v":1,"event":"encryption_ready"}"#)
            .await
            .unwrap();
        control::write(
            &mut peer,
            br#"{"v":1,"event":"profile_error","error":"profile_marker_missing"}"#,
        )
        .await
        .unwrap();
        let stop = CancellationToken::new();
        stop.cancel();
        tokio::select! {
            biased;
            () = stop.cancelled() => {},
            _ = control::read(&mut reader) => panic!("cancel branch must win"),
        }
        assert_eq!(
            after_failure(&mut reader).await,
            Some("profile_marker_missing")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failure_drain_has_a_fixed_deadline_and_two_frame_limit() {
        let (mut peer, mut reader) = tokio::io::duplex(4096);
        let start = tokio::time::Instant::now();
        assert_eq!(after_failure(&mut reader).await, None);
        assert_eq!(start.elapsed(), Duration::from_millis(250));
        for _ in 0..2 {
            control::write(&mut peer, br#"{"v":1,"event":"ready"}"#)
                .await
                .unwrap();
        }
        control::write(
            &mut peer,
            br#"{"v":1,"event":"profile_error","error":"unsafe_profile"}"#,
        )
        .await
        .unwrap();
        assert_eq!(after_failure(&mut reader).await, None);
        assert_eq!(
            record(&control::read(&mut reader).await.unwrap()),
            Some("unsafe_profile")
        );
    }
}
