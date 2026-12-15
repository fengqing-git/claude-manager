//! Account copies the company delivers through the Claude Manager server (`docs/membership.md`,
//! "公司交付的帳號"). While someone is signed in, the daemon checks at start, right after a
//! sign-in and every five minutes: it imports each pending copy for this platform without
//! asking, remembers the delivery it came from, and tells the server how it went. The copy's
//! proxy arrives as an ordinary one; only the monitoring list makes it the company's
//! (`crate::company_proxy`). Nothing happens while signed out, and a delivery for the other
//! platform is never touched.

pub(crate) mod download;
mod import;
mod managed;
mod wire;

use std::sync::Arc;

use cm_proto::DeliveryState;
use tokio::time::Instant;

use self::download::Files;
use self::import::Handled;
use crate::auth::client::Call;
use crate::daemon::Daemon;

/// Failure reports the server has not heard yet: `(delivery, code)`.
#[derive(Default)]
struct Unsent(Vec<(String, String)>);

/// Checks until the daemon stops; nothing without an account server.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let (Some(intervals), Some(mut changes)) =
        (daemon.auth.intervals(), daemon.auth.watch_changes())
    else {
        return;
    };
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move {
        let files = Files::new(daemon.paths.data_dir());
        let mut unsent = Unsent::default();
        let mut next = Instant::now();
        let mut was_signed_in = daemon.auth.is_signed_in();
        loop {
            tokio::select! {
                () = daemon.shutdown.cancelled() => return,
                () = tokio::time::sleep_until(next) => {
                    if daemon.auth.is_signed_in() {
                        tokio::select! {
                            () = daemon.shutdown.cancelled() => return,
                            () = check(&daemon, &files, &mut unsent) => {}
                        }
                    }
                    next = Instant::now() + intervals.deliveries;
                }
                changed = changes.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let is_signed_in = daemon.auth.is_signed_in();
                    if is_signed_in && !was_signed_in {
                        next = Instant::now();
                    }
                    was_signed_in = is_signed_in;
                }
            }
        }
    });
}

async fn check(daemon: &Arc<Daemon>, files: &Files, unsent: &mut Unsent) {
    managed::sync(daemon).await;
    let platform = crate::auth::device::manifest_platform();
    let listed = daemon
        .auth
        .authed_bytes(Call::get(format!("/v1/deliveries?platform={platform}")))
        .await
        .and_then(|bytes| wire::deliveries(&bytes, platform));
    let deliveries = match listed {
        Ok(deliveries) => deliveries,
        Err(error) => {
            tracing::info!(code = %error.code, "could not check for delivered accounts");
            return;
        }
    };
    resend(daemon, unsent).await;
    files
        .keep_only(
            &deliveries
                .iter()
                .map(|delivery| delivery.id.clone())
                .collect::<Vec<_>>(),
        )
        .await;
    for delivery in &deliveries {
        if let Handled::Failed(error) = import::handle(daemon, files, delivery).await {
            tracing::warn!(delivery = %delivery.id, code = %error.code, "a delivered account could not be imported");
            let code = error.code.as_str().to_owned();
            if !import::report_failed(daemon, &delivery.id, &code).await {
                unsent.0.retain(|(id, _)| *id != delivery.id);
                unsent.0.push((delivery.id.clone(), code));
            }
            import::publish(daemon, delivery, DeliveryState::Failed, |update| {
                update.error = Some(error);
            });
        }
    }
    // New imports are reported at once.
    if !deliveries.is_empty() {
        managed::sync(daemon).await;
    }
}

async fn resend(daemon: &Daemon, unsent: &mut Unsent) {
    let pending = std::mem::take(&mut unsent.0);
    for (delivery, code) in pending {
        if !import::report_failed(daemon, &delivery, &code).await {
            unsent.0.push((delivery, code));
        }
    }
    unsent.0.truncate(100);
}
