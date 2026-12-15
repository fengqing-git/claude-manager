//! One subscription of a plugin: the daemon's events it asked for and may hear, by their
//! public names, in the order they happened, until either side ends it.

use std::sync::Arc;

use cm_plugin_channel::{EndReason, EventMessage, FromDaemon, Unsubscribe};
use cm_proto::Event;
use cm_proto::plugin_api;
use tokio::sync::broadcast::{self, error::RecvError};

use super::calls::Context;
use super::channel::{self, Channel, SharedIds};
use super::checks;
use super::gate::Wanted;
use super::registry::EventTarget;

/// The event as the plugin gets it, if this subscription is for it.
pub(crate) fn message(
    event: &Event,
    wanted: &[Wanted],
    subscription: u64,
    context: &Context,
) -> Option<EventMessage> {
    let api = plugin_api::event_exposure(event).api()?;
    let wanted = wanted.iter().find(|wanted| wanted.api == api)?;
    let account = event.instance();
    let grant = context.gate.grant();
    if grant.is_account_level() {
        let theirs = wanted.target == EventTarget::Account
            && account.is_some_and(|account| grant.may_act_for(account));
        if !theirs {
            return None;
        }
    }
    let event = checks::event(event);
    let data = match serde_json::to_value(event.as_ref()).ok()? {
        serde_json::Value::Object(mut fields) => fields.remove("data").unwrap_or_default(),
        _ => serde_json::Value::Null,
    };
    Some(EventMessage {
        subscription,
        name: api.to_owned(),
        account: account.map(|account| account.to_string()),
        json: data.to_string(),
    })
}

/// Sends the plugin what it subscribed to until the subscription or the channel ends; a
/// plugin that reads too slowly loses the subscription, and is told so.
pub(crate) async fn forward(
    mut events: broadcast::Receiver<Event>,
    wanted: Vec<Wanted>,
    subscription: u64,
    context: Arc<Context>,
    channel: Arc<Channel>,
    ids: SharedIds,
) {
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(_)) => {
                channel::forget(&ids, subscription);
                let ended = FromDaemon::Unsubscribe(Unsubscribe {
                    subscription,
                    reason: Some(EndReason::Lagged),
                });
                let _ = channel.send(ended).await;
                return;
            }
            Err(RecvError::Closed) => return,
        };
        let Some(message) = message(&event, &wanted, subscription, &context) else {
            continue;
        };
        if channel.send(FromDaemon::Event(message)).await.is_err() {
            return;
        }
    }
}
