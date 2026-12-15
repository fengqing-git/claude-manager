//! Subscriptions through a real channel and gate, to a pretend daemon's events.

use cm_model::{ProxyId, SessionId};
use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::testing::{Delivery, Subscription};
use cm_plugin_channel::{ApiError, EndReason, ErrorCode};
use cm_proto::{Event, Removed};

use super::fakes::{Run, alice, bob, grant};

fn code(outcome: Result<Subscription, ApiError>) -> ErrorCode {
    outcome.err().unwrap().code
}

fn removed(id: cm_model::InstanceId) -> Event {
    Event::InstanceRemoved(Removed { id })
}

async fn next_event(subscription: &mut Subscription) -> cm_plugin_channel::EventMessage {
    match subscription.next().await {
        Some(Delivery::Event(message)) => message,
        other => panic!("expected an event, got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_subscription_is_checked_whole() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    let plugin = &run.plugin;
    let cases: [(&[&str], ErrorCode); 8] = [
        (&["official.news"], ErrorCode::Unavailable),
        (&["snapshot"], ErrorCode::Denied),
        (&["auth.changed"], ErrorCode::Denied),
        (&["plugin.uiMessage"], ErrorCode::Denied),
        (&["instance.changed"], ErrorCode::Unavailable),
        (&["nothing.here"], ErrorCode::Unavailable),
        (&["accounts.changed", "proxies.changed"], ErrorCode::Denied),
        (&[], ErrorCode::Invalid),
    ];
    for (names, expected) in cases {
        assert_eq!(code(plugin.subscribe(names).await), expected, "{names:?}");
    }
    let many: Vec<&str> = std::iter::repeat_n("accounts.changed", 65).collect();
    assert_eq!(code(plugin.subscribe(&many).await), ErrorCode::Invalid);
    plugin
        .subscribe(&["accounts.changed", "accounts.changed"])
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn events_come_by_their_public_names_in_order() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read", "proxies"], &[])).await;
    let mut subscription = run
        .plugin
        .subscribe(&["accounts.removed", "proxies.removed"])
        .await
        .unwrap();
    run.host.emit(removed(alice()));
    run.host.emit(Event::SessionClosed(cm_proto::SessionClosed {
        instance: alice(),
        session: SessionId::generate(),
    }));
    let proxy = ProxyId::generate();
    run.host.emit(Event::ProxyRemoved(Removed { id: proxy }));
    let first = next_event(&mut subscription).await;
    assert_eq!(
        (
            first.name.as_str(),
            first.account.clone(),
            first.json.clone()
        ),
        (
            "accounts.removed",
            Some(alice().to_string()),
            format!("{{\"id\":\"{}\"}}", alice())
        )
    );
    let second = next_event(&mut subscription).await;
    assert_eq!(
        (second.name.as_str(), second.account, second.json),
        ("proxies.removed", None, format!("{{\"id\":\"{proxy}\"}}"))
    );
    // Frames are taken in order: once the call is answered, the subscription is over.
    subscription.unsubscribe();
    run.plugin
        .call("storage.keys", serde_json::json!({}))
        .await
        .unwrap();
    run.host.emit(removed(bob()));
    run.plugin
        .call("storage.keys", serde_json::json!({}))
        .await
        .unwrap();
    assert!(subscription.try_next().is_none());
}

#[tokio::test(start_paused = true)]
async fn a_plugin_of_accounts_hears_only_its_accounts() {
    let run = Run::start(grant(
        AttachKind::Account,
        &["accounts.read", "proxies"],
        &[alice()],
    ))
    .await;
    let plugin = &run.plugin;
    assert_eq!(
        code(plugin.subscribe(&["proxies.changed"]).await),
        ErrorCode::Denied
    );
    assert_eq!(
        code(plugin.subscribe(&["delivery.changed"]).await),
        ErrorCode::Denied
    );
    let mut subscription = plugin.subscribe(&["accounts.removed"]).await.unwrap();
    run.host.emit(removed(bob()));
    run.host.emit(removed(alice()));
    let only = next_event(&mut subscription).await;
    assert_eq!(only.account, Some(alice().to_string()));
}

#[tokio::test(start_paused = true)]
async fn a_plugin_that_falls_behind_is_told_and_unsubscribed() {
    let run = Run::with_events(grant(AttachKind::App, &["accounts.read"], &[]), 4).await;
    let mut subscription = run.plugin.subscribe(&["accounts.removed"]).await.unwrap();
    for _ in 0..10 {
        run.host.emit(removed(alice()));
    }
    let ended = loop {
        match subscription.next().await {
            Some(Delivery::Event(_)) => {}
            other => break other,
        }
    };
    assert_eq!(ended, Some(Delivery::Ended(Some(EndReason::Lagged))));
    // It may subscribe again.
    run.plugin.subscribe(&["accounts.removed"]).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_plugin_holds_at_most_64_subscriptions() {
    let run = Run::start(grant(AttachKind::App, &["accounts.read"], &[])).await;
    let mut held = Vec::new();
    for _ in 0..64 {
        held.push(run.plugin.subscribe(&["accounts.changed"]).await.unwrap());
    }
    assert_eq!(
        code(run.plugin.subscribe(&["accounts.changed"]).await),
        ErrorCode::Invalid
    );
    held.pop().unwrap().unsubscribe();
    // The unsubscribe goes first, in order.
    run.plugin.subscribe(&["accounts.changed"]).await.unwrap();
}
