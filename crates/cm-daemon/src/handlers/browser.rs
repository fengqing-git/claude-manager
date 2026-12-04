use cm_netstack::{NetConfig, NetStack};
use cm_proto::{
    ApiError, BrowserState, BrowserStatus, BrowserUnavailableReason, ClaudeExtensionStatus,
    InstanceTarget, OpenBrowser,
};
use std::sync::Arc;
use std::time::Duration;

use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn open(daemon: &Daemon, params: OpenBrowser) -> Result<BrowserStatus, ApiError> {
    open_checked(daemon, params, None, false).await
}

pub(crate) async fn ensure_for_tools(
    daemon: &Daemon,
    instance: cm_model::InstanceId,
) -> Result<BrowserStatus, ApiError> {
    open_checked(
        daemon,
        OpenBrowser {
            instance,
            url: None,
        },
        None,
        true,
    )
    .await
}

/// Claude Code asked for a sign-in (`/login`, or one the app started). Only Claude's
/// authorization pages become sign-ins, and Linux cannot flood them (`guest_browser`); with the
/// browser in Linux, only one the app started takes the focus (`open_in_linux`).
pub(crate) async fn open_login(
    daemon: &Daemon,
    request: cm_proto::LoginRequest,
) -> Result<BrowserStatus, ApiError> {
    open_checked(
        daemon,
        OpenBrowser {
            instance: request.instance,
            url: Some(request.url),
        },
        Some(request.request_id),
        false,
    )
    .await
}

async fn open_checked(
    daemon: &Daemon,
    params: OpenBrowser,
    login: Option<cm_model::LoginRequestId>,
    reuse_existing: bool,
) -> Result<BrowserStatus, ApiError> {
    if let Some(url) = params.url.as_deref() {
        super::super::browser::validate_url(url)?;
    }
    // The account's browser is then Google Chrome in its Linux: nothing of this computer's
    // browser, its proxy or its identity is involved.
    if crate::browser::is_off(daemon) {
        return open_in_linux(daemon, params, login, reuse_existing).await;
    }
    let opening = daemon.browsers.begin_open().await?;
    // Keep the proxy's store record and credentials stable through launch.
    let _settings = tokio::select! {
        () = daemon.shutdown.cancelled() => return Err(ApiError::disconnected()),
        guard = daemon.proxy_updates.read() => guard,
    };
    let id = params.instance;
    let lock = daemon.instance_update_lock(id);
    let _guard = tokio::select! {
        () = daemon.shutdown.cancelled() => return Err(ApiError::disconnected()),
        guard = lock.lock() => guard,
    };
    if daemon.shutdown.is_cancelled() {
        return Err(ApiError::disconnected());
    }
    if let Some(request) = login
        && !daemon
            .logins
            .pending()
            .iter()
            .any(|pending| pending.request_id == request && pending.instance == id)
    {
        return Err(ApiError::not_found("sign-in", request));
    }
    let instance = daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    let identity = match daemon
        .store
        .call(move |store| store.browser_identity(id))
        .await
    {
        Ok(identity) => identity,
        Err(_) => {
            return Ok(daemon
                .browsers
                .blocked(id, BrowserUnavailableReason::IdentityCorrupt)
                .await);
        }
    };
    let Some(proxy) = instance.proxy_id else {
        return Ok(daemon
            .browsers
            .blocked(id, BrowserUnavailableReason::ProxyUnavailable)
            .await);
    };
    let upstream = match crate::proxy_upstream::load(&daemon.store, &daemon.secrets, proxy).await {
        Ok((_, upstream)) => upstream,
        Err(_) => {
            return Ok(daemon
                .browsers
                .blocked(id, BrowserUnavailableReason::ProxyUnavailable)
                .await);
        }
    };
    if let Some(status) = daemon.browsers.admission(id).await {
        return Ok(status);
    }
    daemon.auth.permit(&instance)?;
    // Through the proxy engine this starts (or shares) the proxy's core.
    let endpoint = match daemon.proxy_cores.proxy_endpoint(proxy, upstream).await {
        Ok(endpoint) => endpoint,
        Err(error) => {
            tracing::warn!(instance = %id, code = %error.code, "the browser's proxy engine could not start");
            return Ok(daemon
                .browsers
                .blocked(id, BrowserUnavailableReason::ProxyUnavailable)
                .await);
        }
    };
    let location = if daemon.browsers.status(id).await.state == BrowserState::Running {
        None
    } else {
        let resolve = crate::browser::location::resolve(
            &endpoint.config,
            &daemon.endpoints.exit_ip,
            &daemon.endpoints.geolocation,
        );
        tokio::select! {
            () = daemon.shutdown.cancelled() => return Err(ApiError::disconnected()),
            result = tokio::time::timeout(Duration::from_secs(10), resolve) => {
                match result {
                    Ok(Ok(location)) => Some(location),
                    Ok(Err(error)) => {
                        tracing::debug!(%error, "browser proxy location unavailable");
                        None
                    }
                    Err(_) => None,
                }
            }
        }
    };
    let account = daemon
        .instances
        .get(id)
        .and_then(|handle| handle.account().cloned());
    let network = if let Some(account) = account {
        account.browser_network(&instance).await?
    } else {
        None
    };
    if daemon.shutdown.is_cancelled() {
        return Err(ApiError::disconnected());
    }
    let network = network.unwrap_or_else(|| {
        // No account runtime to share: a gateway of its own, which follows the core.
        let net = Arc::new(NetStack::new(NetConfig::with_kind(
            endpoint.config.clone(),
            endpoint.kind(),
        )));
        crate::proxy_core::follow(&net, endpoint);
        net
    });
    if reuse_existing {
        opening.ensure(instance, identity, network, location).await
    } else {
        opening
            .open(instance, identity, network, params.url.as_deref(), location)
            .await
    }
}

/// Shows the page in the account's Google Chrome (`crate::guest_browser`). This computer has no
/// browser running for it, so the answer says stopped; a sign-in waiting for that page is done
/// with, since there is nothing more to hand on. One with a code to paste stays: its link is
/// what is left should Chrome not install.
async fn open_in_linux(
    daemon: &Daemon,
    params: OpenBrowser,
    login: Option<cm_model::LoginRequestId>,
    reuse_existing: bool,
) -> Result<BrowserStatus, ApiError> {
    if reuse_existing {
        return Err(ApiError::invalid_request(
            "the account's browser is in its Linux, which tools on this computer do not drive",
        ));
    }
    let id = params.instance;
    let instance = daemon
        .store
        .call(move |store| store.instance(id))
        .await?
        .ok_or_else(|| ApiError::not_found("account", id))?;
    if daemon.shutdown.is_cancelled() {
        return Err(ApiError::disconnected());
    }
    let pending: Vec<_> = daemon
        .logins
        .pending()
        .into_iter()
        .filter(|request| request.instance == id)
        .collect();
    if let Some(request) = login
        && !pending.iter().any(|waiting| waiting.request_id == request)
    {
        return Err(ApiError::not_found("sign-in", request));
    }
    daemon.auth.permit(&instance)?;
    let url = params
        .url
        .as_deref()
        .map(crate::browser::validate_url)
        .transpose()?;
    // A sign-in the app started may take the focus; one any program in Linux asked for (a
    // `/login` in a terminal) is shown without it, so Linux cannot pull the keyboard to itself.
    let is_persons = login.is_none_or(|request| daemon.logins.session_of(request).is_some());
    match &url {
        Some(url) if !is_persons => daemon.guest_browser.show_from_guest(id, url),
        _ => daemon.guest_browser.show(id, url.as_ref()),
    }
    for waiting in pending {
        let is_this =
            login == Some(waiting.request_id) || params.url.as_deref() == Some(&waiting.url);
        if is_this && !crate::login::is_manual_sign_in(&waiting.url) {
            daemon
                .logins
                .finish(waiting.request_id, cm_proto::LoginOutcome::Dismissed);
        }
    }
    Ok(BrowserStatus::stopped(id))
}

pub(crate) async fn close(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<BrowserStatus, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let lock = daemon.instance_update_lock(instance.id);
    let _guard = lock.lock().await;
    daemon
        .browsers
        .close(instance.id, crate::browser::CloseCause::Requested)
        .await
}

pub(crate) async fn status(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<BrowserStatus, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    if crate::browser::is_off(daemon) {
        return Ok(BrowserStatus::stopped(instance.id));
    }
    Ok(daemon.browsers.status(instance.id).await)
}

/// Reads the account browser's profile; works whether or not the browser is open.
pub(crate) async fn claude_extension(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ClaudeExtensionStatus, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    // The old browser's profile says nothing about the account's browser now.
    if crate::browser::is_off(daemon) {
        return Ok(ClaudeExtensionStatus {
            instance: instance.id,
            is_installed: false,
        });
    }
    let profile = daemon.paths.instance_dir(instance.id).join("browser");
    let is_installed = tokio::task::spawn_blocking(move || {
        crate::browser::claude_extension::is_installed(&profile)
    })
    .await
    .map_err(|_| ApiError::internal("the browser's profile could not be read"))?;
    Ok(ClaudeExtensionStatus {
        instance: instance.id,
        is_installed,
    })
}
