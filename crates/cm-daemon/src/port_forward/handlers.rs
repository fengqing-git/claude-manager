use std::net::Ipv4Addr;
use std::sync::Arc;

use cm_proto::{ApiError, NewPortForward, PortForward, PortForwardTarget, UpdatePortForward};
use cm_store::PortForwardRecord;

use super::{interfaces, listener, view};
use crate::daemon::Daemon;
use crate::resolve;

const MAX_RULES: usize = 64;

pub(crate) async fn list(daemon: &Arc<Daemon>) -> Result<Vec<PortForward>, ApiError> {
    daemon.ports.sync(daemon).await?;
    let records = daemon.store.call(|store| store.port_forwards()).await?;
    let mut views = Vec::with_capacity(records.len());
    for record in records {
        views.push(view(daemon, &record).await?);
    }
    Ok(views)
}

pub(crate) async fn add(
    daemon: &Arc<Daemon>,
    params: NewPortForward,
) -> Result<PortForward, ApiError> {
    let _mutation = daemon.ports.mutations.lock().await;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let records = daemon.store.call(|store| store.port_forwards()).await?;
    if records.len() >= MAX_RULES {
        return Err(
            ApiError::invalid_request("at most 64 TCP forwarding rules are supported")
                .with_param("reason", "too_many_rules"),
        );
    }
    let rule = PortForwardRecord {
        id: uuid::Uuid::now_v7().to_string(),
        instance: instance.id,
        bind_address: params.bind_address,
        host_port: params.host_port,
        guest_port: params.guest_port,
        enabled: params.enabled,
    };
    validate(daemon, &rule, &records).await?;
    save(daemon, rule).await
}

pub(crate) async fn update(
    daemon: &Arc<Daemon>,
    params: UpdatePortForward,
) -> Result<PortForward, ApiError> {
    let _mutation = daemon.ports.mutations.lock().await;
    check_id(&params.id)?;
    let records = daemon.store.call(|store| store.port_forwards()).await?;
    let old = records
        .iter()
        .find(|rule| rule.id == params.id)
        .ok_or_else(|| ApiError::not_found("TCP forwarding rule", &params.id))?;
    let rule = PortForwardRecord {
        id: old.id.clone(),
        instance: old.instance,
        bind_address: params.bind_address,
        host_port: params.host_port,
        guest_port: params.guest_port,
        enabled: params.enabled,
    };
    validate(daemon, &rule, &records).await?;
    save(daemon, rule).await
}

pub(crate) async fn remove(
    daemon: &Arc<Daemon>,
    params: PortForwardTarget,
) -> Result<(), ApiError> {
    let _mutation = daemon.ports.mutations.lock().await;
    check_id(&params.id)?;
    daemon
        .store
        .call(move |store| store.remove_port_forward(&params.id))
        .await?;
    daemon.ports.sync(daemon).await.map(drop)
}

fn check_id(id: &str) -> Result<(), ApiError> {
    uuid::Uuid::parse_str(id)
        .map(|_| ())
        .map_err(|_| ApiError::invalid_request("invalid TCP forwarding rule id"))
}

async fn validate(
    daemon: &Daemon,
    rule: &PortForwardRecord,
    records: &[PortForwardRecord],
) -> Result<(), ApiError> {
    if rule.host_port == 0 || rule.guest_port == 0 {
        return Err(
            ApiError::invalid_request("TCP ports must be between 1 and 65535")
                .with_param("reason", "invalid_port"),
        );
    }
    let ip = rule.bind_address.parse::<Ipv4Addr>().ok();
    if !ip.is_some_and(|ip| {
        ip.to_string() == rule.bind_address && (ip == Ipv4Addr::LOCALHOST || ip.is_private())
    }) {
        return Err(ApiError::invalid_request(
            "select 127.0.0.1 or an assigned private IPv4 address",
        )
        .with_param("reason", "invalid_bind_address"));
    }
    if rule.enabled
        && rule.bind_address != "127.0.0.1"
        && !interfaces::allowed(&rule.bind_address, &super::interfaces().await?)
    {
        return Err(
            ApiError::invalid_request("the selected local IPv4 address is unavailable")
                .with_param("reason", "address_unavailable"),
        );
    }
    if records.iter().any(|other| {
        rule.enabled
            && other.enabled
            && other.id != rule.id
            && other.host_port == rule.host_port
            && other.bind_address == rule.bind_address
    }) {
        return Err(ApiError::invalid_request(
            "a rule already uses this local IPv4 address and TCP port",
        )
        .with_param("reason", "port_in_use"));
    }
    let unchanged_listener = records.iter().any(|old| {
        old.id == rule.id
            && old.host_port == rule.host_port
            && old.bind_address == rule.bind_address
    }) && daemon.ports.listening(&rule.id).await;
    if rule.enabled && !unchanged_listener {
        listener::bind(rule).map_err(|error| {
            ApiError::invalid_request("cannot bind the selected IPv4 address and TCP port")
                .with_param("reason", listener::bind_reason(&error))
        })?;
    }
    Ok(())
}

async fn save(daemon: &Arc<Daemon>, rule: PortForwardRecord) -> Result<PortForward, ApiError> {
    let saved = rule.clone();
    daemon
        .store
        .call(move |store| store.save_port_forward(&saved))
        .await?;
    daemon.ports.sync(daemon).await?;
    daemon.ports.rules_added();
    tokio::task::yield_now().await;
    view(daemon, &rule).await
}
