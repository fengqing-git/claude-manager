//! No password or proxy credential ever reaches the log or an error, whatever happens to a
//! backup. Everything the daemon logs, at every level, is captured for this one test, which is
//! why it has a test binary of its own.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io;
use std::sync::{Arc, Mutex, PoisonError};

use cm_model::ProxyCredentials;
use cm_proto::method;
use cm_proto::{ApiError, NewProxy};
use common::backup::{create_with, inspect, restore_with};
use common::{TestDaemon, create_instance, project_dir, share};
use tempfile::TempDir;
use tracing::Level;

const BACKUP_PASSWORD: &str = "backup-secret-6d9f2c41";
const WRONG_PASSWORD: &str = "wrong-secret-0b7e55aa";
const SHORT_PASSWORD: &str = "short-8a1f";
const PROXY_USER: &str = "proxy-user-31c5e7";
const PROXY_PASSWORD: &str = "proxy-secret-94e0d3b8";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl Capture {
    fn text(&self) -> String {
        let bytes = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        String::from_utf8_lossy(&bytes).into_owned()
    }
}

impl io::Write for Capture {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn describe(error: &ApiError) -> String {
    format!("{error} {:?} {:?}", error.params, error)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn passwords_never_reach_the_log_or_errors() {
    let capture = Capture::default();
    let writer = capture.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let mut errors = Vec::new();
    let files = TempDir::new().unwrap();
    let path = files.path().join("settings.cmbackup");
    let project = project_dir();

    let source = TestDaemon::start().await;
    let client = source.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "tokyo".into(),
            host: "proxy.example.com".into(),
            port: 1080,
            link: None,
            credentials: Some(ProxyCredentials {
                username: PROXY_USER.into(),
                password: PROXY_PASSWORD.into(),
            }),
            front: None,
        })
        .await
        .unwrap();
    let work = create_instance(&client, "Work", Some(proxy.id))
        .await
        .instance;
    share(&client, project.path(), work.id).await;
    errors.push(
        create_with(&client, &path, SHORT_PASSWORD, false)
            .await
            .unwrap_err(),
    );
    create_with(&client, &path, BACKUP_PASSWORD, false)
        .await
        .unwrap();
    errors.push(
        create_with(&client, &path, BACKUP_PASSWORD, false)
            .await
            .unwrap_err(),
    );
    errors.push(inspect(&client, &path, WRONG_PASSWORD).await.unwrap_err());
    inspect(&client, &path, BACKUP_PASSWORD).await.unwrap();
    source.stop().await;

    let target = TestDaemon::start().await;
    let client = target.client().await;
    errors.push(
        restore_with(&client, &path, WRONG_PASSWORD)
            .await
            .unwrap_err(),
    );
    restore_with(&client, &path, BACKUP_PASSWORD).await.unwrap();
    restore_with(&client, &path, BACKUP_PASSWORD).await.unwrap();
    let sealed = std::fs::read(&path).unwrap();
    let damaged = files.path().join("damaged.cmbackup");
    std::fs::write(&damaged, &sealed[..sealed.len() - 7]).unwrap();
    errors.push(
        restore_with(&client, &damaged, BACKUP_PASSWORD)
            .await
            .unwrap_err(),
    );
    target.stop().await;

    let log = capture.text();
    assert!(log.contains("created a backup"), "the log was captured");
    assert!(log.contains("restored a backup"), "the log was captured");
    assert!(log.contains("refused a backup"), "the log was captured");
    let errors: Vec<String> = errors.iter().map(describe).collect();
    assert_eq!(errors.len(), 5);
    for secret in [
        BACKUP_PASSWORD,
        WRONG_PASSWORD,
        SHORT_PASSWORD,
        PROXY_USER,
        PROXY_PASSWORD,
    ] {
        assert!(!log.contains(secret), "{secret} reached the log");
        for error in &errors {
            assert!(
                !error.contains(secret),
                "{secret} reached an error: {error}"
            );
        }
    }
}
