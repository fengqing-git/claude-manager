//! Which accounts get an account-level plugin, as the plugins run.

use std::collections::BTreeMap;
use std::sync::Arc;

use cm_proto::PluginGrantEnd;
use pretty_assertions::assert_eq;

use super::AccountText;
use super::testing::{ID, Pretend, SLUG, account, forecast};

fn text() -> AccountText {
    AccountText::new(
        SLUG,
        BTreeMap::from([("commands/coach.md".to_owned(), "Coach.\n".to_owned())]),
    )
}

#[tokio::test]
async fn offers_a_plugin_to_the_accounts_it_is_attached_to_only() {
    let pretend = Pretend::new();
    let (alice, bob) = (account(1), account(2));
    pretend
        .start("1.0.0", &[alice], forecast(), Some(text()))
        .await;
    let offers = pretend.plugins.offers(alice);
    assert_eq!(offers.len(), 1);
    assert_eq!((offers[0].id.as_str(), offers[0].slug.as_str()), (ID, SLUG));
    assert!(offers[0].running_since.is_some());
    assert_eq!(offers[0].text, Some(Arc::new(text())));
    assert!(pretend.plugins.offers(bob).is_empty());
    assert!(pretend.plugins.offer(ID, bob).is_none());
}

#[tokio::test]
async fn follows_new_attachments_updates_and_removal() {
    let pretend = Pretend::new();
    let (alice, bob) = (account(1), account(2));
    let mut changes = pretend.plugins.changes();
    pretend.start("1.0.0", &[alice], forecast(), None).await;
    assert!(changes.has_changed().unwrap());
    changes.mark_unchanged();
    pretend.start("1.1.0", &[bob], forecast(), None).await;
    assert!(changes.has_changed().unwrap());
    assert!(pretend.plugins.offer(ID, alice).is_none());
    assert_eq!(pretend.plugins.offer(ID, bob).unwrap().version, "1.1.0");
    changes.mark_unchanged();
    pretend
        .plugins
        .stop(ID, PluginGrantEnd::PluginStopped)
        .await;
    assert!(changes.has_changed().unwrap());
    assert!(pretend.plugins.offers(bob).is_empty());
}
