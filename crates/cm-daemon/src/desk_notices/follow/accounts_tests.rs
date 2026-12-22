use std::time::Duration;

use cm_model::Color;
use cm_proto::{DeskNoticeBody, DeskNoticeSource, DeskNotices, Removed, StatusChanged};
use serde_json::json;

use super::super::testing::{Watched, last_left, only};
use super::*;
use crate::desk_notices::chats::failed;
use crate::desk_notices::samples::{at, chat, instance, read};

const SIX: Duration = Duration::from_secs(6);

fn view(name: &str, signed_in_as: Option<&str>, sign_in_ended: bool) -> InstanceView {
    let at = "2026-12-22T09:00:00Z";
    InstanceView {
        instance: read(json!({
            "id": instance(), "slot": 1, "name": name, "color": "blue", "avatar": "v1",
            "proxyId": null,
            "environment": {"timezone": "UTC", "locale": "en_US.UTF-8"},
            "resources": {"cpus": 4, "memoryMib": 4096, "diskGib": 32},
            "shareSessions": false, "sortOrder": 1, "createdAt": at, "updatedAt": at,
        })),
        status: InstanceStatus {
            signed_in_as: signed_in_as.map(str::to_owned),
            sign_in_ended,
            ..InstanceStatus::stopped(at.parse().unwrap())
        },
        proxy_hidden: false,
        managed: false,
    }
}

fn told(follower: &mut Follower, view: InstanceView) {
    follower.hear(&Event::InstanceStatus(Box::new(StatusChanged {
        instance: view.instance.id,
        status: view.status,
    })));
}

const MAIL: Option<&str> = Some("someone@example.com");

fn follower(view: InstanceView) -> (Follower, Watched) {
    let watched = Watched::new();
    let mut follower = Follower::new(Arc::clone(&watched.window));
    follower.all(&[view]);
    (follower, watched)
}

async fn shown(watched: &Watched) -> DeskNotices {
    watched.after(SIX).await
}

#[tokio::test(start_paused = true)]
async fn an_account_whose_sign_in_ended_is_told_until_it_signs_in() {
    let (mut follower, watched) = follower(view("Work", MAIL, false));
    assert!(shown(&watched).await.notices.is_empty());
    told(&mut follower, view("Work", MAIL, true));
    let list = shown(&watched).await;
    let notice = only(&list);
    assert_eq!(notice.body, DeskNoticeBody::SignInNeeded { chat: None });
    let account = notice.source.account.as_ref().unwrap();
    assert_eq!(
        (account.name.as_str(), account.color),
        ("Work", Color::Blue)
    );
    assert_eq!(account.avatar.as_deref(), Some("v1"));
    assert_eq!(notice.brief.who, "Work");

    told(&mut follower, view("Work", MAIL, false));
    let list = shown(&watched).await;
    assert!(list.notices.is_empty());
    assert_eq!(last_left(&list), Some(DeskNoticeEnd::Over));
}

/// Its conversations found out first; signing in ends what they said of it too.
#[tokio::test(start_paused = true)]
async fn signing_in_ends_the_card_whoever_told_of_it() {
    let (mut follower, watched) = follower(view("Work", None, false));
    let card = failed(
        &chat("s"),
        Some("Please run /login"),
        &DeskNoticeSource::default(),
        at(),
    );
    let owner = Owner::ChatEnd("s".to_owned());
    watched
        .window
        .set(&owner, vec![card], |_| DeskNoticeEnd::Over);
    told(&mut follower, view("Work", None, false));
    assert_eq!(shown(&watched).await.notices.len(), 1, "nothing changed");
    told(&mut follower, view("Work", MAIL, false));
    assert!(shown(&watched).await.notices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_account_that_goes_takes_its_card_along() {
    let (mut follower, watched) = follower(view("Work", MAIL, true));
    assert_eq!(shown(&watched).await.notices.len(), 1);
    follower.hear(&Event::InstanceRemoved(Removed { id: instance() }));
    assert!(shown(&watched).await.notices.is_empty());

    // Gone while nobody told of it.
    let (mut follower, watched) = self::follower(view("Work", MAIL, true));
    assert_eq!(shown(&watched).await.notices.len(), 1);
    follower.all(&[]);
    assert!(shown(&watched).await.notices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_card_follows_the_account_s_name() {
    let (mut follower, watched) = follower(view("Work", MAIL, true));
    shown(&watched).await;
    follower.hear(&Event::InstanceChanged(Box::new(view("Lab", MAIL, true))));
    assert_eq!(only(&shown(&watched).await).brief.who, "Lab");
}
