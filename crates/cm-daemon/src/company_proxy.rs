//! Proxies the company manages through the monitoring list (`docs/monitoring.md`, 「公司管理的
//! 代理」). An account whose Linux is signed in to a listed seat becomes company-managed for
//! good: its proxy is hidden (a copy of the user's own, when it used one) and locked, and the
//! company replaces it from the admin site. Every change goes through the ordinary
//! proxy-change path, so a running account switches at once.

use std::collections::BTreeSet;
use std::sync::Arc;

use cm_model::{Instance, InstanceId, ProxyId};
use cm_proto::{ApiError, Event};
use cm_store::CompanyRevision;
use jiff::Timestamp;
use sha2::{Digest, Sha256};

use crate::daemon::Daemon;
use crate::hidden_proxy::{self, HiddenProxy};

/// How a seat's revisions are recorded: SHA-256 of its normalized address, so the database
/// never holds the address itself.
pub(crate) fn seat_key(normalized: &str) -> String {
    Sha256::digest(normalized.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Makes the account company-managed. One on a proxy of the user's gets a hidden copy of it,
/// so the user's own stays usable for other accounts; when that copy fails (the secret
/// store), the account is still locked and the copy is tried again later.
pub(crate) async fn manage(daemon: &Arc<Daemon>, instance: InstanceId) -> Result<(), ApiError> {
    let _settings = daemon.proxy_updates.write().await;
    let lock = daemon.instance_update_lock(instance);
    let _updating = lock.lock().await;
    let found = daemon
        .store
        .call(move |store| {
            let Some(account) = store.instance(instance)? else {
                return Ok(None);
            };
            let visible = match account.proxy_id {
                Some(proxy) if !store.is_proxy_hidden(proxy)? => Some(proxy),
                _ => None,
            };
            Ok(Some((store.is_company_managed(instance)?, visible)))
        })
        .await?;
    let Some((is_managed, visible)) = found else {
        return Ok(());
    };
    if !is_managed {
        daemon
            .store
            .call(move |store| store.manage_company_proxy(instance, None, Timestamp::now()))
            .await?;
        tracing::info!(%instance, "the company now manages the account's proxy");
        publish(daemon, instance).await;
    }
    if let Some(visible) = visible {
        copy(daemon, instance, visible).await?;
    }
    Ok(())
}

/// Moves the account from the user's proxy `visible` to a hidden copy of it.
async fn copy(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    visible: ProxyId,
) -> Result<(), ApiError> {
    let (_, upstream) =
        crate::proxy_upstream::load(&daemon.store, &daemon.secrets, visible).await?;
    let hidden = HiddenProxy::from_upstream(upstream)?;
    let has_credentials = hidden.credentials.is_some();
    let id = ProxyId::generate();
    hidden_proxy::save(&daemon.secrets, id, hidden).await?;
    let row = hidden_proxy::row(id, has_credentials, Timestamp::now());
    let switched = daemon
        .store
        .call(move |store| {
            store.manage_company_proxy(instance, Some(&row), row.updated_at)?;
            store.instance(instance)
        })
        .await;
    match switched {
        Ok(Some(updated)) => {
            tracing::info!(%instance, "the account now uses its own hidden copy of its proxy");
            switched_to(daemon, updated).await;
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(error) => {
            hidden_proxy::forget(&daemon.secrets, id).await;
            Err(error)
        }
    }
}

/// Puts the company's `proxy`, revision `revision` of the account's seat, in place as the
/// account's hidden proxy, marking it company-managed if it wasn't. Whether it is in place now
/// (or was already): `false` when the account is gone.
pub(crate) async fn apply(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    revision: CompanyRevision,
    proxy: HiddenProxy,
) -> Result<bool, ApiError> {
    let _settings = daemon.proxy_updates.write().await;
    let lock = daemon.instance_update_lock(instance);
    let _updating = lock.lock().await;
    let found = daemon
        .store
        .call(move |store| {
            let Some(account) = store.instance(instance)? else {
                return Ok(None);
            };
            let hidden = match account.proxy_id {
                Some(proxy) if store.is_proxy_hidden(proxy)? => Some(proxy),
                _ => None,
            };
            Ok(Some((store.company_revision(instance)?, hidden)))
        })
        .await?;
    let Some((applied, hidden)) = found else {
        return Ok(false);
    };
    let is_applied = applied.is_some_and(|applied| {
        applied.seat == revision.seat && applied.revision >= revision.revision
    });
    if is_applied {
        return Ok(true);
    }
    let number = revision.revision;
    match hidden {
        Some(id) => replace(daemon, instance, id, proxy, revision).await?,
        None => attach(daemon, instance, proxy, revision).await?,
    }
    tracing::info!(%instance, revision = number, "applied the company's proxy");
    Ok(true)
}

/// The account keeps its hidden proxy's id; its secret changes.
async fn replace(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    id: ProxyId,
    proxy: HiddenProxy,
    revision: CompanyRevision,
) -> Result<(), ApiError> {
    let has_credentials = proxy.credentials.is_some();
    let previous = hidden_proxy::load(&daemon.secrets, id).await.ok();
    hidden_proxy::save(&daemon.secrets, id, proxy).await?;
    let recorded = daemon
        .store
        .call(move |store| {
            store.record_company_proxy(
                instance,
                id,
                has_credentials,
                &revision,
                Timestamp::now(),
            )?;
            // It may exit elsewhere now.
            store.forget_confirmed(&BTreeSet::from([id]))
        })
        .await;
    if let Err(error) = recorded {
        if let Some(previous) = previous
            && let Err(undo) = hidden_proxy::save(&daemon.secrets, id, previous).await
        {
            tracing::warn!(code = %undo.code, "could not put back a hidden proxy");
        }
        return Err(error);
    }
    daemon.regions.way_changed([&id]);
    crate::handlers::proxies::apply_to_accounts(daemon, id, &BTreeSet::from([instance])).await;
    daemon.regions.look(id, None);
    crate::region::announce(daemon, &[instance]).await;
    Ok(())
}

/// An account without a hidden proxy (none, or one of the user's) gets a new one.
async fn attach(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    proxy: HiddenProxy,
    revision: CompanyRevision,
) -> Result<(), ApiError> {
    let has_credentials = proxy.credentials.is_some();
    let id = ProxyId::generate();
    hidden_proxy::save(&daemon.secrets, id, proxy).await?;
    let row = hidden_proxy::row(id, has_credentials, Timestamp::now());
    let attached = daemon
        .store
        .call(move |store| {
            store.attach_company_proxy(instance, &row, &revision)?;
            store.instance(instance)
        })
        .await;
    match attached {
        Ok(Some(updated)) => {
            switched_to(daemon, updated).await;
            Ok(())
        }
        Ok(None) => Ok(()),
        Err(error) => {
            hidden_proxy::forget(&daemon.secrets, id).await;
            Err(error)
        }
    }
}

/// The account's runtime takes its new proxy, and clients hear of it.
async fn switched_to(daemon: &Daemon, updated: Instance) {
    if let Some(handle) = daemon.instances.get(updated.id) {
        handle.config_changed(updated.clone(), false);
        if let Some(account) = handle.account() {
            account.proxy_changed(&updated).await;
        }
    }
    daemon.regions.tell();
    if let Some(proxy) = updated.proxy_id {
        daemon.regions.look_lately(proxy);
    }
    let view = crate::views::instance_view(daemon, updated).await;
    daemon
        .events
        .publish(Event::InstanceChanged(Box::new(view)));
}

async fn publish(daemon: &Daemon, instance: InstanceId) {
    match daemon
        .store
        .call(move |store| store.instance(instance))
        .await
    {
        Ok(Some(account)) => {
            let view = crate::views::instance_view(daemon, account).await;
            daemon
                .events
                .publish(Event::InstanceChanged(Box::new(view)));
        }
        Ok(None) => {}
        Err(error) => {
            tracing::warn!(%instance, code = %error.code, "could not read a company-managed account");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seats_are_recorded_by_hash() {
        let key = seat_key("seat@example.com");
        assert_eq!(key.len(), 64);
        assert!(key.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert!(!key.contains("seat"));
        assert_eq!(key, seat_key("seat@example.com"));
        assert_ne!(key, seat_key("other@example.com"));
    }
}
