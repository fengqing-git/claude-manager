//! `conversations.labels`, `conversations.rename`, `conversations.pin` and
//! `conversations.delete` through the protocol: titles and pins kept per account across
//! restarts, the `conversations.labels` event, refusals, and deleting forgetting them. Which
//! files a deletion removes is tested against real folders in `src/conversations/removal.rs`
//! and, for Linux, in `cm-instance`'s `conversation_files`.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_proto::{
    ConversationLabel, DeleteConversation, ErrorCode, Event, InstanceTarget, PinConversation,
    RenameConversation, StartInstance, method,
};
use common::{TestDaemon, fast_timing, next_event, ready_instance};

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

fn target(instance: &str) -> InstanceTarget {
    InstanceTarget {
        instance: instance.into(),
    }
}

fn rename(instance: &str, session: &str, title: Option<&str>) -> RenameConversation {
    RenameConversation {
        instance: instance.into(),
        session: session.into(),
        title: title.map(str::to_owned),
    }
}

fn pin(instance: &str, session: &str, pinned: bool) -> PinConversation {
    PinConversation {
        instance: instance.into(),
        session: session.into(),
        pinned,
    }
}

fn label(session: &str, title: Option<&str>, pinned: bool) -> ConversationLabel {
    ConversationLabel {
        session: session.into(),
        title: title.map(str::to_owned),
        pinned,
    }
}

#[tokio::test]
async fn titles_and_pins_are_kept_per_account_and_across_restarts() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let work = ready_instance(&client, "Work").await.instance.id;
    ready_instance(&client, "Home").await;

    let empty = client
        .call::<method::ConversationsLabels>(target("Work"))
        .await
        .unwrap();
    assert_eq!(empty.instance, work);
    assert!(empty.labels.is_empty());

    let renamed = client
        .call::<method::ConversationsRename>(rename("Work", FIRST, Some("  Fix the login  ")))
        .await
        .unwrap();
    assert_eq!(renamed.labels, [label(FIRST, Some("Fix the login"), false)]);
    let Event::ConversationLabelsChanged(told) = next_event(&mut events, |event| {
        matches!(event, Event::ConversationLabelsChanged(_))
    })
    .await
    else {
        unreachable!();
    };
    assert_eq!(told, renamed);

    client
        .call::<method::ConversationsPin>(pin("Work", SECOND, true))
        .await
        .unwrap();
    let pinned = client
        .call::<method::ConversationsPin>(pin("Work", FIRST, true))
        .await
        .unwrap();
    // Pinned in the order they were pinned.
    assert_eq!(
        pinned.labels,
        [
            label(SECOND, None, true),
            label(FIRST, Some("Fix the login"), true)
        ]
    );
    assert!(
        client
            .call::<method::ConversationsLabels>(target("Home"))
            .await
            .unwrap()
            .labels
            .is_empty()
    );

    let dir = daemon.stop().await;
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    let kept = client
        .call::<method::ConversationsLabels>(target("Work"))
        .await
        .unwrap();
    assert_eq!(kept, pinned);

    // An empty title goes back to the automatic one; unpinning leaves nothing to keep.
    client
        .call::<method::ConversationsRename>(rename("Work", FIRST, Some("   ")))
        .await
        .unwrap();
    client
        .call::<method::ConversationsPin>(pin("Work", SECOND, false))
        .await
        .unwrap();
    let left = client
        .call::<method::ConversationsLabels>(target("Work"))
        .await
        .unwrap();
    assert_eq!(left.labels, [label(FIRST, None, true)]);
    daemon.stop().await;
}

#[tokio::test]
async fn bad_sessions_titles_and_accounts_are_refused() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;

    for session in ["", "../../etc", "0b7c6f2e", "x; rm -rf ~"] {
        let refused = client
            .call::<method::ConversationsRename>(rename("Work", session, Some("x")))
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{session}");
        assert_eq!(refused.param("session"), Some("invalid"));
        let refused = client
            .call::<method::ConversationsDelete>(DeleteConversation {
                instance: "Work".into(),
                session: session.into(),
                stop: true,
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{session}");
    }
    let refused = client
        .call::<method::ConversationsRename>(rename("Work", FIRST, Some("two\nlines")))
        .await
        .unwrap_err();
    assert_eq!(refused.param("title"), Some("invalid"));
    let refused = client
        .call::<method::ConversationsRename>(rename("Work", FIRST, Some(&"x".repeat(201))))
        .await
        .unwrap_err();
    assert_eq!(refused.param("title"), Some("tooLong"));
    let refused = client
        .call::<method::ConversationsPin>(pin("Nobody", FIRST, true))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    assert!(
        client
            .call::<method::ConversationsLabels>(target("Work"))
            .await
            .unwrap()
            .labels
            .is_empty()
    );
    daemon.stop().await;
}

#[tokio::test]
async fn deleting_needs_a_running_account_and_forgets_the_title_and_pin() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    ready_instance(&client, "Work").await;
    client
        .call::<method::ConversationsRename>(rename("Work", FIRST, Some("Old work")))
        .await
        .unwrap();
    client
        .call::<method::ConversationsPin>(pin("Work", SECOND, true))
        .await
        .unwrap();
    let delete = |session: &str| DeleteConversation {
        instance: "Work".into(),
        session: session.into(),
        stop: false,
    };

    let refused = client
        .call::<method::ConversationsDelete>(delete(FIRST))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
    assert_eq!(
        client
            .call::<method::ConversationsLabels>(target("Work"))
            .await
            .unwrap()
            .labels
            .len(),
        2,
        "nothing is forgotten while it can't be deleted"
    );

    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let deleted = client
        .call::<method::ConversationsDelete>(delete(FIRST))
        .await
        .unwrap();
    // A simulated account has no files; only what the app kept goes.
    assert_eq!(deleted.removed, 0);
    let Event::ConversationLabelsChanged(told) = next_event(&mut events, |event| {
        matches!(event, Event::ConversationLabelsChanged(labels) if labels.labels.iter().all(|label| label.session == SECOND))
    })
    .await
    else {
        unreachable!();
    };
    assert_eq!(told.labels, [label(SECOND, None, true)]);

    let gone = client
        .call::<method::ConversationsDelete>(delete(FIRST))
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    daemon.stop().await;
}
