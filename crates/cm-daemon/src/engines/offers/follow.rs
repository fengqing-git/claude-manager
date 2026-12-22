//! What says that somebody may have signed in, or that there is nothing left to ask: the accounts
//! as they change, the official page's returns, and authorizations that start.

use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{EngineAuthorizationState, Event};
use tokio::sync::broadcast::error::RecvError;

use crate::daemon::Daemon;

/// Asks about every sign-in of an account's Claude Desktop from here on.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let mut returns = daemon.guest_browser.sign_in_returns();
    // Before any client hears of it: what an earlier daemon asked may have no reason any more.
    let mut changed = look_at_all(daemon);
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            {
                let Some(daemon) = daemon.upgrade() else {
                    return;
                };
                for instance in std::mem::take(&mut changed) {
                    daemon.engine_offers.keep(instance).await;
                }
            }
            tokio::select! {
                event = events.recv() => {
                    let Some(daemon) = daemon.upgrade() else {
                        return;
                    };
                    match event {
                        Ok(event) => changed.extend(heard(&daemon, event)),
                        Err(RecvError::Lagged(_)) => changed = look_at_all(&daemon),
                        Err(RecvError::Closed) => return,
                    }
                }
                returned = returns.recv() => {
                    let (Some(daemon), Ok(instance)) = (daemon.upgrade(), returned) else {
                        continue;
                    };
                    if daemon.engine_offers.returned(&daemon, instance) {
                        changed.push(instance);
                    }
                }
            }
        }
    });
}

/// The accounts there is something new to keep of.
fn look_at_all(daemon: &Arc<Daemon>) -> Vec<InstanceId> {
    let offers = &daemon.engine_offers;
    daemon
        .instances
        .all_with_ids()
        .into_iter()
        .filter(|(id, handle)| offers.look(daemon, *id, handle, handle.engine_setting()))
        .map(|(id, _)| id)
        .collect()
}

/// The account there is something new to keep of after `event`.
fn heard(daemon: &Arc<Daemon>, event: Event) -> Option<InstanceId> {
    let offers = &daemon.engine_offers;
    let (instance, is_changed) = match event {
        Event::InstanceStatus(changed) => {
            let id = changed.instance;
            let handle = daemon.instances.get(id)?;
            let setting = handle.engine_setting();
            (id, offers.look(daemon, id, &handle, setting))
        }
        // The company's now: not for the person to decide.
        Event::InstanceChanged(view) if view.managed => {
            let id = view.instance.id;
            (id, offers.change(id, |account| account.asked = None))
        }
        Event::InstanceChanged(view) => {
            let id = view.instance.id;
            let handle = daemon.instances.get(id)?;
            // The handle has a new setting a moment later than this says so.
            (id, offers.look(daemon, id, &handle, view.instance.engine))
        }
        // It looks up whom it is for while it starts, before it installs a browser. Who signs in
        // after that is another sign-in.
        Event::EngineAuthorization(started)
            if matches!(
                started.state,
                EngineAuthorizationState::Starting {
                    is_preparing_browser: false
                }
            ) =>
        {
            let id = started.instance;
            let is_changed = offers.change(id, |account| {
                account.authorizing(started.engine, started.email.as_deref());
            });
            (id, is_changed)
        }
        Event::InstanceRemoved(removed) => {
            offers.forget(removed.id);
            return None;
        }
        _ => return None,
    };
    is_changed.then_some(instance)
}
