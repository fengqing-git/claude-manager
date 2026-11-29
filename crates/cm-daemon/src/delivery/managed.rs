//! Accounts the company delivered: telling the server they were imported. Their proxy is an
//! ordinary one now; only the monitoring list makes an account's proxy the company's.

use cm_model::InstanceId;
use cm_store::ManagedAccountRecord;

use super::wire::{Outcome, ProxyApplied};
use crate::auth::client::Call;
use crate::daemon::Daemon;

/// Reports unreported imports, and acknowledges proxy revisions an earlier version applied.
/// The proxies themselves now come through the monitoring list (`crate::company_proxy`), so
/// `GET /v1/managed-accounts` is no longer read.
pub(super) async fn sync(daemon: &Daemon) {
    let Some(records) = records(daemon).await else {
        return;
    };
    if records.is_empty() {
        return;
    }
    report_unreported(daemon).await;
    acknowledge(daemon).await;
}

async fn records(daemon: &Daemon) -> Option<Vec<ManagedAccountRecord>> {
    match daemon.store.call(|store| store.managed_accounts()).await {
        Ok(records) => Some(records),
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read the managed accounts");
            None
        }
    }
}

/// Tells the server about imports it has not heard of yet.
pub(super) async fn report_unreported(daemon: &Daemon) {
    let Some(records) = records(daemon).await else {
        return;
    };
    for record in records.into_iter().filter(|record| !record.is_reported) {
        let instance = record.instance;
        let Ok(Some(account)) = daemon
            .store
            .call(move |store| store.instance(instance))
            .await
        else {
            continue;
        };
        report_imported(daemon, &record.delivery_id, instance, account.name.as_str()).await;
    }
}

/// Tells the server the delivery became `instance`, and remembers that it heard.
pub(super) async fn report_imported(
    daemon: &Daemon,
    delivery: &str,
    instance: InstanceId,
    name: &str,
) {
    let call = Call::post(
        format!("/v1/deliveries/{delivery}/result"),
        &Outcome::Imported {
            account_id: instance.to_string(),
            account_name: name.to_owned(),
        },
    );
    if let Err(error) = daemon.auth.authed_bytes(call).await {
        tracing::info!(delivery, code = %error.code, "could not report an imported delivery; trying again later");
        return;
    }
    if let Err(error) = daemon
        .store
        .call(move |store| store.set_delivery_reported(instance))
        .await
    {
        tracing::warn!(code = %error.code, "could not remember a reported delivery");
    }
}

/// Tells the server each revision an earlier version applied here that it has not heard of.
async fn acknowledge(daemon: &Daemon) {
    let Some(records) = records(daemon).await else {
        return;
    };
    for record in records
        .into_iter()
        .filter(|record| record.acknowledged_revision < record.proxy_revision)
    {
        let revision = record.proxy_revision;
        let call = Call::post(
            format!("/v1/managed-accounts/{}/proxy-applied", record.delivery_id),
            &ProxyApplied { revision },
        );
        if let Err(error) = daemon.auth.authed_bytes(call).await {
            tracing::info!(code = %error.code, "could not acknowledge the company's proxy; trying again later");
            continue;
        }
        let instance = record.instance;
        if let Err(error) = daemon
            .store
            .call(move |store| store.set_acknowledged_revision(instance, revision))
            .await
        {
            tracing::warn!(code = %error.code, "could not remember an acknowledged proxy");
        }
    }
}
