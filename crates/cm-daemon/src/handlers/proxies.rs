mod definition;

use std::collections::BTreeSet;
use std::num::NonZeroU16;
use std::sync::Arc;

use cm_model::{Host, InstanceId, Proxy, ProxyCredentials, ProxyId, ProxyName, ValidationError};
use cm_proto::{
    ApiError, CredentialsChange, DraftProxy, ErrorCode, Event, NewProxy, ProxyCheck, ProxyLink,
    ProxyLinkPreview, ProxyTarget, Removed, UpdateProxy,
};
use cm_proxy_link::LinkSecret;
use jiff::Timestamp;

use self::definition::Definition;
pub(crate) use self::definition::forget_core;
use crate::daemon::Daemon;
use crate::errors::api;
use crate::hidden_proxy::Node;
use crate::proxy_check;

pub(crate) async fn list(daemon: &Daemon) -> Result<Vec<Proxy>, ApiError> {
    daemon.store.call(|store| store.list_proxies()).await
}

pub(crate) async fn create(daemon: &Daemon, params: NewProxy) -> Result<Proxy, ApiError> {
    let name = ProxyName::parse(&params.name).map_err(api)?;
    let is_address_given =
        !params.host.trim().is_empty() || params.port != 0 || params.credentials.is_some();
    let definition = Definition::from_params(
        params.link.as_deref(),
        is_address_given,
        &params.host,
        params.port,
        params.credentials,
    )?;
    let now = Timestamp::now();
    let mut proxy = Proxy {
        id: ProxyId::generate(),
        name,
        host: definition.host.clone(),
        port: definition.port,
        has_credentials: false,
        protocol: definition.protocol,
        detail: None,
        created_at: now,
        updated_at: now,
    };
    definition.describe(&mut proxy);
    let saved = proxy.clone();
    daemon
        .store
        .call(move |store| store.create_proxy(&saved))
        .await?;
    if let Err(error) = definition::save_secret(daemon, proxy.id, &definition.secret).await {
        // Keep the store and the Keychain in agreement.
        let id = proxy.id;
        let _ = daemon.store.call(move |store| store.delete_proxy(id)).await;
        return Err(error);
    }
    tracing::info!(proxy = %proxy.id, protocol = proxy.protocol.as_str(), "created a proxy");
    daemon.events.publish(Event::ProxyChanged(proxy.clone()));
    Ok(proxy)
}

pub(crate) async fn update(daemon: &Daemon, params: UpdateProxy) -> Result<Proxy, ApiError> {
    let _settings = daemon.proxy_updates.write().await;
    let id = params.id;
    let current = visible(daemon, id).await?;
    let mut updated = current.clone();
    if let Some(name) = &params.patch.name {
        updated.name = ProxyName::parse(name).map_err(api)?;
    }
    let is_address_changed = params.patch.host.is_some()
        || params.patch.port.is_some()
        || !matches!(params.credentials, CredentialsChange::Keep);
    let replacement = match &params.patch.link {
        Some(link) => Some(Definition::from_params(
            Some(link),
            is_address_changed,
            "",
            0,
            None,
        )?),
        None if is_address_changed && !current.protocol.is_native() => {
            return Err(ApiError::invalid_request(
                "this proxy's server and secrets change only with a new link",
            ));
        }
        None => None,
    };
    if let Some(host) = &params.patch.host {
        updated.host = Host::parse(host).map_err(api)?;
    }
    if let Some(number) = params.patch.port {
        updated.port = port(number)?;
    }
    if let CredentialsChange::Set(credentials) = &params.credentials {
        credentials.validate().map_err(api)?;
    }
    let locked = daemon
        .store
        .call(move |store| {
            Ok(store
                .list_instances()?
                .into_iter()
                .filter(|instance| instance.proxy_id == Some(id))
                .map(|instance| instance.id)
                .collect::<BTreeSet<_>>())
        })
        .await?;
    let mut guards = Vec::with_capacity(locked.len());
    for instance in &locked {
        guards.push(daemon.instance_update_lock(*instance).lock_owned().await);
    }
    // A VM start may read the updated proxy before its runtime update is delivered.
    // Close browsers first so their fixed location cannot outlive the old route.
    for instance in &locked {
        let instance = *instance;
        let still_uses_proxy = daemon
            .store
            .call(move |store| {
                Ok(store
                    .instance(instance)?
                    .is_some_and(|instance| instance.proxy_id == Some(id)))
            })
            .await?;
        if still_uses_proxy {
            daemon
                .browsers
                .close(instance, crate::browser::CloseCause::ProxyChanged)
                .await?;
        }
    }
    let replaced_core = match &replacement {
        Some(definition) => {
            definition.describe(&mut updated);
            Some(replace_secret(daemon, &current, definition).await?)
        }
        None => {
            change_credentials(daemon, id, params.credentials, &mut updated).await?;
            None
        }
    };
    updated.updated_at = Timestamp::now();
    let saved = updated.clone();
    let stored = daemon
        .store
        .call(move |store| store.update_proxy(&saved))
        .await;
    if let Err(error) = stored {
        if let Some(previous) = replaced_core.flatten() {
            definition::restore_core(daemon, id, previous.0).await;
        }
        return Err(error);
    }
    if replacement.is_some() {
        forget_replaced(daemon, &current, &updated).await;
    }
    daemon.events.publish(Event::ProxyChanged(updated.clone()));
    apply_to_accounts(daemon, id, &locked).await;
    // SSH connections made through the old settings close too.
    daemon.ssh_servers.proxy_changed(id).await;
    drop(guards);
    Ok(updated)
}

/// The node a replacement overwrote (`None` inside when there was none), to put back if
/// saving the row fails.
struct ReplacedCore(Option<zeroize::Zeroizing<Vec<u8>>>);

/// Stores the secret of `definition`, which replaces `current`'s whole definition. Credentials
/// a SOCKS5 replacement leaves out are removed here, as `CredentialsChange::Clear` would.
async fn replace_secret(
    daemon: &Daemon,
    current: &Proxy,
    definition: &Definition,
) -> Result<Option<ReplacedCore>, ApiError> {
    let id = current.id;
    match &definition.secret {
        LinkSecret::Core(_) => {
            let previous = if current.protocol.is_native() {
                None
            } else {
                definition::stored_core(daemon, id).await?
            };
            definition::save_secret(daemon, id, &definition.secret).await?;
            Ok(Some(ReplacedCore(previous)))
        }
        LinkSecret::Socks(None) if current.has_credentials => {
            forget_credentials_checked(daemon, id).await?;
            Ok(None)
        }
        LinkSecret::Socks(_) => {
            definition::save_secret(daemon, id, &definition.secret).await?;
            Ok(None)
        }
    }
}

/// After a replacement is saved: the secret of the kind the proxy no longer uses goes.
async fn forget_replaced(daemon: &Daemon, previous: &Proxy, updated: &Proxy) {
    if updated.protocol.is_native() {
        if !previous.protocol.is_native() {
            forget_core(daemon, updated.id).await;
        }
    } else if previous.has_credentials {
        forget_socks_credentials(daemon, updated.id).await;
    }
}

/// A SOCKS5 proxy's credentials, as the edit form changes them.
async fn change_credentials(
    daemon: &Daemon,
    id: ProxyId,
    change: CredentialsChange,
    updated: &mut Proxy,
) -> Result<(), ApiError> {
    match change {
        CredentialsChange::Keep => {}
        CredentialsChange::Clear => {
            forget_credentials_checked(daemon, id).await?;
            updated.has_credentials = false;
        }
        CredentialsChange::Set(credentials) => {
            save_credentials(daemon, id, credentials).await?;
            updated.has_credentials = true;
        }
    }
    Ok(())
}

/// A proxy the user may change; a hidden one is refused as managed.
async fn visible(daemon: &Daemon, id: ProxyId) -> Result<Proxy, ApiError> {
    let (proxy, is_hidden) = daemon
        .store
        .call(move |store| Ok((store.proxy(id)?, store.is_proxy_hidden(id)?)))
        .await?;
    if is_hidden {
        return Err(crate::errors::proxy_managed());
    }
    proxy.ok_or_else(|| ApiError::not_found("proxy", id))
}

/// Accounts using the proxy switch to its new settings at once while Linux runs. `locked`
/// are the accounts whose update lock the caller holds.
pub(crate) async fn apply_to_accounts(daemon: &Daemon, id: ProxyId, locked: &BTreeSet<InstanceId>) {
    let users = daemon
        .store
        .call(|store| store.list_instances())
        .await
        .map(|instances| {
            instances
                .into_iter()
                .filter(|instance| instance.proxy_id == Some(id))
                .collect::<Vec<_>>()
        });
    let users = match users {
        Ok(users) => users,
        Err(error) => {
            tracing::warn!(proxy = %id, code = %error.code, "could not find the proxy's accounts");
            return;
        }
    };
    for previous in users {
        let lock = daemon.instance_update_lock(previous.id);
        let _guard = if locked.contains(&previous.id) {
            None
        } else {
            Some(lock.lock_owned().await)
        };
        let instance = match daemon
            .store
            .call(move |store| store.instance(previous.id))
            .await
        {
            Ok(Some(instance)) if instance.proxy_id == Some(id) => instance,
            Ok(_) => continue,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not reload a proxy account");
                continue;
            }
        };
        if !locked.contains(&instance.id)
            && let Err(error) = daemon
                .browsers
                .close(instance.id, crate::browser::CloseCause::ProxyChanged)
                .await
        {
            tracing::error!(instance = %instance.id, code = %error.code, "could not close a browser before switching proxies");
            continue;
        }
        if let Some(account) = daemon
            .instances
            .get(instance.id)
            .and_then(|handle| handle.account().cloned())
        {
            account.proxy_changed(&instance).await;
        }
    }
}

/// Asks for the exit address through a saved proxy, starting its node when it needs one.
/// A hidden proxy's errors and exit address never show its node.
pub(crate) async fn test(daemon: &Daemon, params: ProxyTarget) -> Result<ProxyCheck, ApiError> {
    let (proxy, upstream) =
        crate::proxy_upstream::load(&daemon.store, &daemon.secrets, params.id).await?;
    let (exit_ip, geolocation) = (&daemon.endpoints.exit_ip, &daemon.endpoints.geolocation);
    let label = proxy.name.as_str();
    if !crate::hidden_proxy::is_row(&proxy) {
        let endpoint = daemon
            .proxy_cores
            .proxy_endpoint(proxy.id, upstream)
            .await?;
        return proxy_check::check_through(&endpoint, exit_ip, geolocation, label).await;
    }
    let node = Node::of(&upstream);
    let is_core = upstream.is_core();
    let endpoint = daemon
        .proxy_cores
        .proxy_endpoint(proxy.id, upstream)
        .await
        .map_err(|error| node.scrub(error))?;
    if !is_core {
        // Dialed directly: the endpoint is the node, and the check keeps its causes out of the log.
        return proxy_check::check_hidden(&endpoint.config, exit_ip, geolocation, label).await;
    }
    // Through Xray the check only ever sees the local endpoint, so its log and causes say
    // nothing of the node; what it answers is still keyed by and scrubbed of the node.
    let check = proxy_check::check_through(&endpoint, exit_ip, geolocation, label)
        .await
        .map_err(|error| node.scrub(error))?;
    Ok(ProxyCheck {
        exit_ip: match check.exit_ip.parse() {
            Ok(ip) => node.exit_token(ip),
            Err(_) => String::new(),
        },
        ..check
    })
}

/// Asks for the exit address through settings that are not saved; errors name `host:port`.
pub(crate) async fn test_draft(
    daemon: &Daemon,
    params: DraftProxy,
) -> Result<ProxyCheck, ApiError> {
    let (upstream, label) = crate::proxy_upstream::draft(&params)?;
    let endpoint = daemon.proxy_cores.endpoint(upstream).await?;
    proxy_check::check_through(
        &endpoint,
        &daemon.endpoints.exit_ip,
        &daemon.endpoints.geolocation,
        &label,
    )
    .await
}

/// Reads a share link or Xray outbound for the add and edit forms; saves nothing.
pub(crate) fn parse_link(params: ProxyLink) -> Result<ProxyLinkPreview, ApiError> {
    let parsed = cm_proxy_link::parse(&params.link).map_err(link_error)?;
    Ok(ProxyLinkPreview {
        protocol: parsed.protocol,
        host: parsed.host.to_string(),
        port: parsed.port.get(),
        detail: parsed.detail,
        name: parsed.name,
        has_credentials: matches!(parsed.secret, LinkSecret::Socks(Some(_))),
        insecure: match &parsed.secret {
            LinkSecret::Core(spec) => spec.summary().is_insecure,
            LinkSecret::Socks(_) => false,
        },
    })
}

pub(crate) fn link_error(error: cm_proxy_link::LinkError) -> ApiError {
    use cm_proxy_link::LinkError;
    let refused = ApiError::new(ErrorCode::ProxyLinkInvalid, error.to_string());
    if let Some(setting) = error.forbidden_setting() {
        return refused
            .with_param("reason", "forbidden_setting")
            .with_param("setting", setting);
    }
    match error {
        LinkError::Environment(setting) => refused
            .with_param("reason", "environment_value")
            .with_param("setting", setting),
        LinkError::Mask(kind) => refused
            .with_param("reason", "forbidden_mask")
            .with_param("setting", kind),
        LinkError::Repeated(_) => refused.with_param("reason", "repeated_setting"),
        _ => refused,
    }
}

pub(crate) async fn delete(daemon: &Daemon, params: ProxyTarget) -> Result<(), ApiError> {
    let id = params.id;
    let proxy = visible(daemon, id).await?;
    let deleted = daemon.store.call(move |store| store.delete_proxy(id)).await;
    if let Err(error) = deleted {
        return Err(match error.code {
            ErrorCode::ProxyInUse => error.with_param("proxy", proxy.name.as_str()),
            _ => error,
        });
    }
    forget_credentials(daemon, id).await;
    daemon.events.publish(Event::ProxyRemoved(Removed { id }));
    Ok(())
}

/// Removes every secret of a proxy that is gone, its SOCKS5 credentials and its node, logging
/// rather than failing: the proxy is already gone.
pub(crate) async fn forget_credentials(daemon: &Daemon, id: ProxyId) {
    forget_socks_credentials(daemon, id).await;
    forget_core(daemon, id).await;
}

/// Removes only the SOCKS5 credentials, logging rather than failing.
pub(crate) async fn forget_socks_credentials(daemon: &Daemon, id: ProxyId) {
    if let Err(error) = forget_credentials_checked(daemon, id).await {
        tracing::warn!(proxy = %id, code = %error.code, "could not remove proxy credentials");
    }
}

async fn forget_credentials_checked(daemon: &Daemon, id: ProxyId) -> Result<(), ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    keychain(move || secrets.delete_proxy_credentials(id)).await
}

async fn save_credentials(
    daemon: &Daemon,
    id: ProxyId,
    credentials: ProxyCredentials,
) -> Result<(), ApiError> {
    let secrets = Arc::clone(&daemon.secrets);
    keychain(move || secrets.set_proxy_credentials(id, &credentials)).await
}

/// Keychain calls block, sometimes on a prompt the user has to answer.
async fn keychain<T: Send + 'static>(
    operation: impl FnOnce() -> Result<T, cm_platform::SecretError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(operation)
        .await
        .map_err(api)?
        .map_err(api)
}

fn port(number: u16) -> Result<NonZeroU16, ApiError> {
    NonZeroU16::new(number).ok_or_else(|| api(ValidationError::Port))
}
