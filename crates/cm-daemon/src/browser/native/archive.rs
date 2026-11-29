use std::io;
use std::sync::Arc;
use std::time::Duration;

use cm_platform::browser_process::BrowserChild;
use cm_proto::BrowserLeftOut;
use serde::Deserialize;
use tokio::io::AsyncReadExt;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::bundle::Bundle;
use super::session;
use crate::browser::control;
use crate::browser::rekey::{LeftOutReceipt, ProfileCopy, encode};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    v: u8,
    event: String,
    profile_crypto: u8,
    format: u8,
    account: String,
    nonce: String,
    stores: u32,
    values: u64,
    #[serde(default)]
    left_out: Option<LeftOutReceipt>,
}

impl Receipt {
    fn validate(self, account: &str, nonce: &str) -> io::Result<BrowserLeftOut> {
        if self.v != 1
            || self.event != "rekey_complete"
            || self.profile_crypto != 1
            || self.format != 1
            || self.account != account
            || self.nonce != nonce
            || self.stores > 100_000
            || self.values > 100_000_000
        {
            return Err(io::Error::other("invalid portable browser receipt"));
        }
        LeftOutReceipt::validate(self.left_out)
    }
}

pub(in crate::browser) async fn rekey(
    copy: ProfileCopy,
    token: &CancellationToken,
) -> io::Result<BrowserLeftOut> {
    let bundle = tokio::task::spawn_blocking(Bundle::installed)
        .await
        .map_err(io::Error::other)?
        .map_err(|error| super::super::rekey::core_unavailable(&error))?;
    rekey_with_bundle(copy, Arc::new(bundle), token).await
}

pub(super) async fn rekey_with_bundle(
    copy: ProfileCopy,
    bundle: Arc<Bundle>,
    token: &CancellationToken,
) -> io::Result<BrowserLeftOut> {
    if !bundle.profile_crypto
        || !bundle.profile_rekey
        || copy.identity.algorithm_version > bundle.fingerprint_algorithm
    {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "the browser core cannot copy encrypted profiles",
        ));
    }
    let mut random = Zeroizing::new([0_u8; 16]);
    getrandom::fill(random.as_mut()).map_err(io::Error::other)?;
    let nonce = encode(&*random);
    let configuration = copy.configuration(&nonce)?;
    let profile = copy.profile.clone();
    let started = tokio::task::spawn_blocking(move || session::start(bundle, &profile, Vec::new()))
        .await
        .map_err(io::Error::other)??;
    let (control, _network, _processes, child, _bundle, _profile, _singleton) = started;
    let mut control = tokio::net::UnixStream::from_std(control)?;
    let operation = async {
        control::write(&mut control, &configuration).await?;
        let ready = control::read(&mut control).await?;
        reject_profile_error(&ready)?;
        if ready
            != serde_json::json!({"v":1,"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":copy.identity.encryption_version,"format":1})
        {
            return Err(io::Error::other(
                "portable browser encryption was not acknowledged",
            ));
        }
        let bytes = control::read_bytes(&mut control).await?;
        let frame: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        reject_profile_error(&frame)?;
        let receipt: Receipt = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let left_out = receipt.validate(&copy.target.as_uuid().simple().to_string(), &nonce)?;
        let mut trailing = [0_u8; 1];
        if control.read(&mut trailing).await? != 0 {
            return Err(io::Error::other("unexpected portable browser response"));
        }
        wait_for_exit(&child).await?;
        match child.try_wait()? {
            Some(status) if status.code == Some(0) => Ok(left_out),
            _ => Err(io::Error::other(
                "portable browser conversion did not complete",
            )),
        }
    };
    let result = tokio::select! {
        () = token.cancelled() => Err(io::Error::new(io::ErrorKind::Interrupted, "browser copy cancelled")),
        result = tokio::time::timeout(Duration::from_secs(600), operation) => {
            result.unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, "browser copy timed out")))
        }
    };
    drop(control);
    if result.is_err() {
        child.signal(false)?;
        if wait_for_exit(&child).await.is_err() {
            child.signal(true)?;
            wait_for_exit(&child).await?;
        }
    }
    result
}

fn reject_profile_error(frame: &serde_json::Value) -> io::Result<()> {
    if frame["v"] != 1 || frame["event"] != "profile_error" {
        return Ok(());
    }
    super::profile_diagnostics::record(frame);
    let kind = match frame["error"].as_str() {
        Some(
            "device_bound_data"
            | "unsupported_encrypted_file"
            | "unsupported_encrypted_column"
            | "unsupported_database_schema"
            | "unsupported_database_table"
            | "unsupported_encrypted_preference"
            | "unsupported_sync_encryption"
            | "database_version_unsupported"
            | "profile_version_unsupported"
            | "session_format_unsupported"
            | "unsupported_preferences_encryption",
        ) => io::ErrorKind::Unsupported,
        Some("encryption_unavailable" | "preference_identity_unavailable") => {
            io::ErrorKind::PermissionDenied
        }
        _ => io::ErrorKind::InvalidData,
    };
    Err(io::Error::new(
        kind,
        "the browser profile could not be copied completely",
    ))
}

async fn wait_for_exit(child: &BrowserChild) -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(3), async {
        while child.try_wait()?.is_none() {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        Ok::<_, io::Error>(())
    })
    .await
    .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "portable browser did not exit"))?
}

#[cfg(test)]
mod tests {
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
    fn archive_diagnostics_log_fixed_codes_without_changing_error_classification() {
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
            let known = serde_json::json!({"v":1,"event":"profile_error","error":"unsupported_database_table","payload":"SECRET-PAYLOAD"});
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
                    &serde_json::json!({"v":1,"event":"ready","payload":"SECRET-OTHER"})
                )
                .is_ok()
            );
        });
        let output = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        assert!(output.contains("unsupported_database_table"));
        assert!(output.contains("unknown_profile_error"));
        assert!(!output.contains("SECRET") && !output.contains("payload"));
        assert_eq!(output.lines().count(), 2);
    }
}
