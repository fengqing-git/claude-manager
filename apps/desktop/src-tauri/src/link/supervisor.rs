//! Keeps the link open: connect (cm-client starts the daemon when none answers, and replaces
//! one of another version or one an update left running), subscribe, pass events on until the
//! connection ends, then try again after a growing pause. A connection that ends unasked is
//! logged with what became of the daemon's process, so a crash reads apart from a stop. While it
//! cannot connect, it checks whether the daemon is waiting for the person to allow keychain
//! access.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_client::{Client, EventStream};
use cm_proto::{ApiError, ErrorCode};

use super::backoff::Backoff;
use super::daemon_exit::{Fate, Watch};
use super::{ConnectionState, Shared};

/// How often a connection attempt still under way checks for a keychain wait.
const KEYCHAIN_CHECK_INTERVAL: Duration = Duration::from_secs(1);

pub(super) async fn run(shared: Arc<Shared>) {
    loop {
        supervise(&shared).await;
        shared.supervising.store(false, Ordering::SeqCst);
        // A `resume` after the last check found this supervisor still running: carry on.
        if shared.stays_down() || shared.supervising.swap(true, Ordering::SeqCst) {
            break;
        }
    }
    tracing::info!("the link to the background service is closed");
}

async fn supervise(shared: &Arc<Shared>) {
    let mut backoff = Backoff::new();
    let mut has_connected = false;
    let mut failures: u32 = 0;
    while !shared.stays_down() {
        match connect_watching_keychain(shared).await {
            Ok((client, mut events)) => {
                backoff.reset();
                failures = 0;
                has_connected = true;
                let pid = client.welcome().pid;
                tracing::info!(
                    daemon_version = %client.welcome().daemon_version,
                    pid,
                    "connected to the background service"
                );
                // One on another computer has a process id of that computer's.
                let daemon = (!shared.is_remote).then(|| Watch::open(pid));
                shared.connected(client);
                while let Some(event) = events.next_event().await {
                    shared.dispatch(&event);
                }
                shared.disconnected();
                if shared.stays_down() {
                    break;
                }
                let fate = match daemon {
                    Some(daemon) => daemon.fate().await,
                    None => Fate::Remote,
                };
                tracing::info!(
                    pid,
                    daemon = %fate,
                    "lost the connection to the background service; reconnecting"
                );
            }
            Err(error) if error.code == ErrorCode::IncompatibleVersion => {
                let daemon_version = error.param("daemonVersion").unwrap_or_default();
                if failures == 0 {
                    tracing::warn!(
                        daemon_version,
                        "a background service of another version is running accounts"
                    );
                }
                failures += 1;
                shared.set_state(ConnectionState::Incompatible {
                    daemon_version: daemon_version.to_owned(),
                });
            }
            Err(error) => {
                // Only the first failure in a row is worth a warning; retries repeat it.
                if failures == 0 {
                    tracing::warn!(code = %error.code, error = %error.message, "could not reach the background service");
                } else {
                    tracing::debug!(code = %error.code, "still unable to reach the background service");
                }
                failures += 1;
                if waits_for_keychain(shared).await {
                    show_keychain_wait(shared);
                } else {
                    shared.set_state(if has_connected {
                        ConnectionState::Reconnecting
                    } else {
                        ConnectionState::Connecting
                    });
                }
            }
        }
        tokio::time::sleep(backoff.next_delay()).await;
    }
}

/// Connects, saying meanwhile when the daemon that has not answered yet waits on the keychain:
/// starting one can take as long as the person takes to answer the prompt.
async fn connect_watching_keychain(
    shared: &Shared,
) -> Result<(Arc<Client>, EventStream), ApiError> {
    let attempt = connect(shared);
    tokio::pin!(attempt);
    let mut checks = tokio::time::interval(KEYCHAIN_CHECK_INTERVAL);
    checks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    checks.tick().await;
    loop {
        tokio::select! {
            outcome = &mut attempt => return outcome,
            _ = checks.tick() => {
                if waits_for_keychain(shared).await {
                    show_keychain_wait(shared);
                }
            }
        }
    }
}

fn show_keychain_wait(shared: &Shared) {
    if *shared.state.borrow() != ConnectionState::WaitingForKeychain {
        tracing::info!("the background service waits for the person to allow keychain access");
    }
    shared.set_state(ConnectionState::WaitingForKeychain);
}

/// Whether the daemon holding the link's folder has been inside a keychain call for longer
/// than an answered one takes.
async fn waits_for_keychain(shared: &Shared) -> bool {
    let Some(paths) = shared.keychain.clone() else {
        return false;
    };
    tokio::task::spawn_blocking(move || cm_platform::keychain_wait(&paths))
        .await
        .is_ok_and(|waited| matches!(waited, Ok(Some(_))))
}

async fn connect(shared: &Shared) -> Result<(Arc<Client>, EventStream), ApiError> {
    let client = Client::connect(&shared.link_options).await?;
    let events = client.subscribe(None).await?;
    Ok((Arc::new(client), events))
}
