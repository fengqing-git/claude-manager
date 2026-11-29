//! The loop's side of the company's proxies: a monitored account becomes company-managed (its
//! proxy hidden and locked, `crate::company_proxy`), and a proxy the company set for a seat,
//! offered in the answer to a report, is put in place for each account signed in to it and
//! then acknowledged. The revision applied is in the store, so an offer the server repeats
//! (its acknowledgment was lost) is only acknowledged again. An offer that can't be used is
//! never acknowledged and is said once in the log, by the kind of problem only.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::ErrorCode;
use cm_store::CompanyRevision;
use tokio::time::Instant;

use super::{Done, Monitor};
use crate::auth::client::Call;
use crate::company_proxy;
use crate::monitoring::offers::{APPLIED_PATH, Applied, Offer};

/// How soon making an account company-managed is tried again after it failed.
const MANAGE_RETRY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct ProxyLoop {
    /// Accounts made company-managed during this run.
    managed: HashSet<InstanceId>,
    /// Accounts being made company-managed (`None`), or not before then after a failure.
    managing: HashMap<InstanceId, Option<Instant>>,
    /// Seats whose offer is being put in place.
    applying: HashSet<String>,
    /// Offers that couldn't be used, already said in the log.
    unusable: HashSet<(String, u64)>,
}

impl ProxyLoop {
    pub(super) fn finished_managing(&mut self, instance: InstanceId, is_done: bool) {
        if is_done {
            self.managing.remove(&instance);
            self.managed.insert(instance);
        } else {
            self.managing
                .insert(instance, Some(Instant::now() + MANAGE_RETRY));
        }
    }

    pub(super) fn finished_offer(&mut self, email: &str) {
        self.applying.remove(email);
    }

    pub(super) fn forget(&mut self, instance: InstanceId) {
        self.managed.remove(&instance);
        self.managing.remove(&instance);
    }
}

impl Monitor {
    /// A monitored account's proxy becomes the company's, once per run (and again after a
    /// failure, at most every [`MANAGE_RETRY`]).
    pub(super) fn manage_proxy(&mut self, id: InstanceId) {
        if !self.saved.accounts.contains_key(&id) || self.proxies.managed.contains(&id) {
            return;
        }
        if let Some(waiting) = self.proxies.managing.get(&id)
            && waiting.is_none_or(|until| Instant::now() < until)
        {
            return;
        }
        self.proxies.managing.insert(id, None);
        let (daemon, done) = (Arc::clone(&self.daemon), self.done.clone());
        tokio::spawn(async move {
            let result = company_proxy::manage(&daemon, id).await;
            if let Err(error) = &result {
                tracing::warn!(instance = %id, code = %error.code, "could not hand the account's proxy to the company; trying again later");
            }
            let _ = done.send(Done::Managed {
                instance: id,
                is_done: result.is_ok(),
            });
        });
    }

    /// Puts each usable offer in place for the accounts signed in to its seat.
    pub(super) fn proxy_offers(&mut self, offers: Vec<Offer>) {
        for offer in offers {
            let accounts: Vec<InstanceId> = self
                .saved
                .accounts
                .iter()
                .filter(|(_, seat)| seat.email == offer.email)
                .map(|(id, _)| *id)
                .collect();
            let Some(&first) = accounts.first() else {
                continue;
            };
            let proxy = match offer.proxy {
                Ok(proxy) => proxy,
                Err(problem) => {
                    if self.proxies.unusable.insert((offer.email, offer.revision)) {
                        tracing::warn!(instance = %first, revision = offer.revision, problem, "the company's proxy could not be read; it is not applied");
                    }
                    continue;
                }
            };
            if !self.proxies.applying.insert(offer.email.clone()) {
                continue;
            }
            let revision = CompanyRevision {
                seat: company_proxy::seat_key(&offer.email),
                revision: offer.revision,
            };
            let (daemon, done) = (Arc::clone(&self.daemon), self.done.clone());
            let email = offer.email;
            tokio::spawn(async move {
                let mut is_applied = true;
                for instance in accounts {
                    match company_proxy::apply(&daemon, instance, revision.clone(), proxy.clone())
                        .await
                    {
                        Ok(true) => {}
                        Ok(false) => is_applied = false,
                        Err(error) => {
                            tracing::warn!(%instance, code = %error.code, "could not apply the company's proxy; trying again with the next report");
                            is_applied = false;
                        }
                    }
                }
                if is_applied {
                    acknowledge(&daemon, &email, revision.revision).await;
                }
                let _ = done.send(Done::Offered { email });
            });
        }
    }
}

/// Tells the server the seat's proxy revision is in place; a failure only waits for the server
/// to offer it again.
async fn acknowledge(daemon: &crate::daemon::Daemon, email: &str, revision: u64) {
    let call = Call::post(APPLIED_PATH, &Applied { email, revision });
    match daemon.auth.authed_bytes(call).await {
        Ok(_) => {}
        Err(error) if error.code == ErrorCode::NotFound => {
            tracing::info!(
                revision,
                "the server does not count this seat as this user's; its proxy stays applied"
            );
        }
        Err(error) => {
            tracing::info!(revision, code = %error.code, "could not acknowledge the company's proxy; trying again with the next report");
        }
    }
}
