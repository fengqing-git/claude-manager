use std::sync::{Arc, Mutex};

use jiff::Timestamp;

use super::super::cookies::fixtures::{Password, chrome_store, encrypt_cbc, sealed};
use super::super::{Vendor, qoder};
use super::server::{Reply, Server};
use super::*;

const DROID_KEY: &str = "fk-SECRET-droid-91";
const COOKIE: &str = "cookie-SECRET-qoder-77";

/// Everything every subscriber layer writes, at every level.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn failing_replies(server: &Server) -> Vec<Reply> {
    vec![
        Reply::Json(401, "{}", None),
        Reply::Json(500, "{}", None),
        Reply::Json(200, "garbage <html>", None),
        Reply::Redirect(server.url().join("elsewhere").unwrap().to_string()),
        Reply::Large(300 * 1024, false),
        Reply::Json(200, "{}", None),
    ]
}

#[tokio::test]
async fn no_credential_reaches_a_log_line_or_a_failure() {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer({
            let capture = capture.clone();
            move || capture.clone()
        })
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let home = tempfile::tempdir().unwrap();
    kimi_credential(home.path(), TOKEN, later());
    gemini_credential(home.path(), TOKEN, later() * 1000);
    let blob = encrypt_cbc(COOKIE, "safe", Some(".qoder.com"));
    chrome_store(
        home.path(),
        "Chrome",
        "Default",
        24,
        &[sealed(
            ".qoder.com",
            "sid",
            blob,
            Timestamp::now().as_second(),
        )],
    );
    let redirected = Server::start(vec![Reply::Json(200, KIMI_BODY, None)]).await;
    let mut outcomes = Vec::new();
    for count in 0..failing_replies(&redirected).len() {
        // Tests on other threads may have cached a callsite's interest while no subscriber
        // listened; this thread's subscriber must see every line.
        tracing::callsite::rebuild_interest_cache();
        let reply = failing_replies(&redirected).swap_remove(count);
        let server = Server::start(vec![reply]).await;
        let plain = place(home.path(), &server, &[]);
        let keyed = place(home.path(), &server, &[("FACTORY_API_KEY", DROID_KEY)]);
        outcomes.push(format!("{:?}", Vendor::Kimi.read(&plain).await));
        outcomes.push(format!("{:?}", Vendor::Gemini.read(&plain).await));
        outcomes.push(format!("{:?}", Vendor::Droid.read(&keyed).await));
        let (unlock, _) = Password::new("safe");
        outcomes.push(format!("{:?}", qoder::read(&plain, Box::new(unlock)).await));
        outcomes.push(format!("{keyed:?}"));
    }
    assert_eq!(redirected.connections(), 0);
    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(
        logs.contains("agent quota answer"),
        "the capture works: {logs}"
    );
    assert!(logs.contains("status=401") && logs.contains("127.0.0.1"));
    for secret in [TOKEN, DROID_KEY, COOKIE, "refresh-never"] {
        assert!(!logs.contains(secret), "{secret} logged");
        for outcome in &outcomes {
            assert!(!outcome.contains(secret), "{secret} in {outcome}");
        }
    }
    assert!(outcomes.iter().any(|outcome| outcome == "Err(Denied)"));
    assert!(
        outcomes
            .iter()
            .all(|outcome| outcome.starts_with("Err(") || outcome.starts_with("Place"))
    );
}
