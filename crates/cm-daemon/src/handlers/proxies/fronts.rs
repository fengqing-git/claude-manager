//! Which proxy another one may go through first: a saved one that people can see, on a route
//! that never comes back to itself and stays short, for itself and for all that go through it.

use std::collections::BTreeMap;
use std::sync::Arc;

use cm_model::{Proxy, ProxyId};
use cm_platform::SecretStore;
use cm_proto::ApiError;
use cm_proxy_link::{CoreSpec, MAX_SERVERS};
use jiff::Timestamp;

use super::definition::Definition;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::proxy_route;
use crate::proxy_upstream::{saved_core, visible_proxies};

/// Refuses `changed`, a new proxy or a saved one as it will be, when its route, or that of one
/// that goes through it, can't be used. `definition` is what replaces its node or address, if
/// anything does. The caller holds `proxy_updates`, so nothing changes until it is saved.
pub(super) async fn check(
    daemon: &Daemon,
    changed: &Proxy,
    definition: Option<&Definition>,
) -> Result<(), ApiError> {
    let mut all = visible_proxies(&daemon.store, changed.front_id.into_iter().collect()).await?;
    all.retain(|proxy| proxy.id != changed.id);
    all.push(changed.clone());
    if changed.front_id.is_none() && proxy_route::behind(changed.id, &all).len() == 1 {
        return Ok(());
    }
    let own = definition.map(|definition| Own::of(definition.core()));
    let (secrets, changed) = (Arc::clone(&daemon.secrets), changed.clone());
    tokio::task::spawn_blocking(move || check_routes(secrets.as_ref(), &changed, own, &all))
        .await
        .map_err(api)?
}

/// Saves the new front of `updated` ahead of the new settings that come with it, if both
/// change: connections made in between go through it with the old ones, and none reaches the
/// new server around it. Whether there was one to save.
pub(super) async fn save_ahead(
    daemon: &Daemon,
    current: &Proxy,
    updated: &Proxy,
) -> Result<bool, ApiError> {
    if updated.front_id.is_none() || updated.front_id == current.front_id {
        return Ok(false);
    }
    save_front(daemon, current, updated.front_id).await?;
    Ok(true)
}

/// Undoes [`save_ahead`] once the old settings are back, logging rather than failing.
pub(super) async fn take_back(daemon: &Daemon, current: &Proxy) {
    if let Err(error) = save_front(daemon, current, current.front_id).await {
        tracing::warn!(proxy = %current.id, code = %error.code, "could not take back a proxy's front");
    }
}

/// `current` with another front. The new time tells whoever read it before that it changed.
async fn save_front(
    daemon: &Daemon,
    current: &Proxy,
    front_id: Option<ProxyId>,
) -> Result<(), ApiError> {
    let saved = Proxy {
        front_id,
        updated_at: Timestamp::now(),
        ..current.clone()
    };
    daemon
        .store
        .call(move |store| store.update_proxy(&saved))
        .await
}

/// What a route needs to know of the changed proxy itself.
struct Own {
    servers: usize,
    is_dialed_over_udp: bool,
}

impl Own {
    fn of(core: Option<&CoreSpec>) -> Self {
        Self {
            servers: core.map_or(1, CoreSpec::server_count),
            is_dialed_over_udp: core.is_some_and(CoreSpec::is_dialed_over_udp),
        }
    }
}

/// `own` is `None` when what is stored for `changed` stays. Blocking.
fn check_routes(
    secrets: &dyn SecretStore,
    changed: &Proxy,
    own: Option<Own>,
    all: &[Proxy],
) -> Result<(), ApiError> {
    let behind = proxy_route::behind(changed.id, all);
    // Its own route first, so that it is the one named when the others only fail with it.
    let others = all
        .iter()
        .filter(|proxy| proxy.id != changed.id && behind.contains(&proxy.id));
    let mut routes = Vec::new();
    for proxy in std::iter::once(changed).chain(others) {
        let fronts =
            proxy_route::fronts(proxy, all).map_err(|error| error.api(proxy.name.as_str()))?;
        routes.push((proxy, fronts));
    }
    let own = match own {
        Some(own) => own,
        None => Own::of(saved_core(secrets, changed)?.as_ref()),
    };
    if changed.front_id.is_some() && own.is_dialed_over_udp {
        return Err(proxy_route::over_udp(changed.name.as_str()));
    }
    let mut counted = BTreeMap::from([(changed.id, own.servers)]);
    for (exit, fronts) in routes {
        let mut servers = 0;
        for proxy in std::iter::once(exit).chain(fronts) {
            servers += *counted
                .entry(proxy.id)
                .or_insert_with(|| stored_servers(secrets, proxy));
        }
        if servers > MAX_SERVERS {
            return Err(proxy_route::too_many_servers(exit.name.as_str()));
        }
    }
    Ok(())
}

/// The servers of another proxy. One that can't be read says so when it is used, and does not
/// hold up a change to this one.
fn stored_servers(secrets: &dyn SecretStore, proxy: &Proxy) -> usize {
    match saved_core(secrets, proxy) {
        Ok(Some(spec)) => spec.server_count(),
        Ok(None) | Err(_) => 1,
    }
}
