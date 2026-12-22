//! What happens to the sign-ins Claude Code asks for (`crate::login`): each page opens in the
//! account's Google Chrome. While Linux has none, Chrome is installed first, with or without a
//! window of the app open.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use cm_model::InstanceId;
use cm_proto::{ApiError, DesktopApp, Event, LoginBrowser, LoginOutcome, LoginRequest};
use tokio::sync::broadcast::error::RecvError;

use crate::runtime::SIGN_IN_CHECKS;
use crate::{daemon::Daemon, handlers, resolve};

pub(crate) fn follow_logins(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let daemon = Arc::downgrade(daemon);
    let pending = Arc::new(tokio::sync::Semaphore::new(16));
    let preparing = Arc::<Preparing>::default();
    tokio::spawn(async move {
        loop {
            let Some(current) = daemon.upgrade() else {
                break;
            };
            let event = tokio::select! {
                () = current.shutdown.cancelled() => break,
                event = events.recv() => event,
            };
            let requests = match event {
                Ok(Event::LoginRequested(request)) => vec![request],
                Err(RecvError::Lagged(_)) => current.logins.pending(),
                Err(RecvError::Closed) => break,
                _ => continue,
            };
            for request in requests {
                match request.browser {
                    Some(LoginBrowser::Preparing) => {
                        prepare(&current, &preparing, request.instance)
                    }
                    // Until the person tries again.
                    Some(LoginBrowser::Failed { .. }) => {}
                    None => open(&current, &pending, request),
                }
            }
        }
    });
}

fn open(daemon: &Arc<Daemon>, pending: &Arc<tokio::sync::Semaphore>, request: LoginRequest) {
    let Ok(permit) = Arc::clone(pending).try_acquire_owned() else {
        return;
    };
    let daemon = Arc::clone(daemon);
    tokio::spawn(async move {
        let _permit = permit;
        if !daemon
            .logins
            .pending()
            .iter()
            .any(|pending| pending.request_id == request.request_id)
        {
            return;
        }
        // `open_login` hands the page on to the account's Linux and finishes the
        // request itself.
        let _ = handlers::browser::open_login(&daemon, request).await;
    });
}

/// The accounts whose Google Chrome is being installed for a sign-in.
#[derive(Default)]
struct Preparing(Mutex<HashSet<InstanceId>>);

impl Preparing {
    fn accounts(&self) -> std::sync::MutexGuard<'_, HashSet<InstanceId>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Installs the account's Google Chrome, once for all its sign-ins that wait, and lets them go
/// on or say why they cannot.
fn prepare(daemon: &Arc<Daemon>, preparing: &Arc<Preparing>, instance: InstanceId) {
    if !preparing.accounts().insert(instance) {
        return;
    }
    let (daemon, preparing) = (Arc::clone(daemon), Arc::clone(preparing));
    tokio::spawn(async move {
        let installed = tokio::select! {
            installed = install(&daemon, instance) => installed,
            () = daemon.shutdown.cancelled() => return,
        };
        // First: a sign-in asked for from here on starts its own.
        preparing.accounts().remove(&instance);
        match installed {
            Ok(()) => daemon.logins.browser_ready(instance),
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "a sign-in waits for Google Chrome, which could not be installed");
                daemon.logins.browser_failed(instance, &error);
            }
        }
    });
}

async fn install(daemon: &Daemon, instance: InstanceId) -> Result<(), ApiError> {
    let (_, handle) = resolve::handle(daemon, &instance.to_string()).await?;
    let account = handle
        .account()
        .cloned()
        .ok_or_else(|| ApiError::not_found("account", instance))?;
    account
        .prepare_desktop(DesktopApp::Chrome, &mut |_| {})
        .await?;
    // Claude Code may have given up meanwhile: its page would lead nowhere.
    let mut is_awaited = false;
    for request in daemon.logins.pending() {
        if request.instance != instance || request.browser.is_none() {
            continue;
        }
        if let Some(port) = crate::login::listener_port(&request.url)
            && !account.is_listening(port).await
        {
            daemon
                .logins
                .finish(request.request_id, LoginOutcome::Expired);
        } else {
            is_awaited = true;
        }
    }
    if is_awaited {
        // The checks that began with the link may be over by now.
        account.refresh_signed_in(SIGN_IN_CHECKS);
    }
    Ok(())
}
