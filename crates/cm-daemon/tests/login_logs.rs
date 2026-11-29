//! A sign-in request, with every log line of this workspace's crates captured: the link's
//! state and challenge, and the signed-in address, never appear. A file of its own, because
//! the log subscriber is process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use cm_proto::method;
use cm_proto::{Event, InstanceTarget, LoginOutcome, LoginTarget};
use common::login::{SIGN_IN, ask_to_sign_in, running};
use common::next_event;
use common::real::RealDaemon;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn codes_state_and_addresses_never_reach_the_log() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(
            "cm_daemon=trace,cm_instance=trace,cm_guest=trace,cm_netstack=trace,cm_vm=trace",
        )
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let daemon = RealDaemon::start().await;
    // Read when Linux is up.
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some("someone@example.com".into());
    let (client, _, project) = running(&daemon).await;
    common::eventually(|| async {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap();
        view.status.signed_in_as.is_some()
    })
    .await;
    let mut events = client.subscribe(None).await.unwrap();
    let session = ask_to_sign_in(&daemon, project.path(), SIGN_IN).await;
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    client
        .call::<method::LoginDismiss>(LoginTarget {
            request_id: request.request_id,
        })
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::LoginFinished(finished) if finished.outcome == LoginOutcome::Dismissed)
    })
    .await;
    drop(session);
    daemon.stop().await;

    let logs = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    assert!(logs.contains("Claude Code asked to sign in"), "{logs}");
    assert!(logs.contains("a sign-in request ended"), "{logs}");
    for secret in ["CHALLENGE-SECRET", "STATE-SECRET", "someone@example.com"] {
        assert!(!logs.contains(secret), "the log shows {secret}:\n{logs}");
    }
}
