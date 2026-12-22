use cm_proto::{ClaudeCodeStatus, ClaudeEngineState, ClaudeEngines};
use serde_json::json;

use super::super::list::Reading;
use super::*;
use crate::team::models::claude;

fn status(state: InstanceState, version: Option<&str>) -> InstanceStatus {
    InstanceStatus {
        state,
        setup: Some(SetupState::Done),
        claude_code: version.map(|version| ClaudeCodeStatus {
            version: Some(version.to_owned()),
            pinned: None,
        }),
        ..InstanceStatus::stopped(Timestamp::UNIX_EPOCH)
    }
}

fn engine(state: ClaudeEngineStanding, email: &str) -> ClaudeEngineState {
    ClaudeEngineState {
        state,
        email: Some(email.to_owned()),
        authorized_as: None,
        organization: None,
    }
}

fn heard(lists: &ClaudeLists, instance: InstanceId, place: EnginePlace, version: &str) {
    let answer = json!({"models": [{"value": "opus", "resolvedModel": "claude-opus-6"}]});
    let reading = Reading::of(&claude(&answer)).unwrap();
    lists.heard((instance, place), reading, Some(version.to_owned()));
}

#[test]
fn claude_code_is_asked_only_while_it_can_answer() {
    let running = |version| status(InstanceState::Running, version);
    assert!(Sight::of(&running(Some("2.1.354"))).is_some());
    assert!(
        Sight::of(&running(None)).is_some(),
        "set up, whatever its version"
    );
    for state in [
        InstanceState::Stopped,
        InstanceState::Stopping,
        InstanceState::Deleting,
    ] {
        assert_eq!(Sight::of(&status(state, Some("2.1.354"))), None);
    }
    let setting_up = InstanceStatus {
        setup: Some(SetupState::Pending),
        ..running(None)
    };
    assert_eq!(Sight::of(&setting_up), None);
}

#[test]
fn the_second_place_is_read_only_while_conversations_can_work_there() {
    let with = |desktop: ClaudeEngineStanding, is_one_sign_in: bool| {
        let engines = ClaudeEngines {
            cli: engine(ClaudeEngineStanding::Ready, "me@example.com"),
            desktop: engine(desktop, "work@example.com"),
            auto: None,
            is_one_sign_in,
            second_email: None,
        };
        let status = InstanceStatus {
            engines: Some(Box::new(engines)),
            ..status(InstanceState::Running, Some("2.1.354"))
        };
        Sight::of(&status).unwrap().places().collect::<Vec<_>>()
    };
    let both = [EnginePlace::Own, EnginePlace::Second];
    assert_eq!(with(ClaudeEngineStanding::Ready, false), both);
    assert_eq!(with(ClaudeEngineStanding::Ready, true), both[..1]);
    assert_eq!(
        with(ClaudeEngineStanding::NeedsAuthorization, false),
        both[..1]
    );
}

#[test]
fn a_start_another_version_and_another_sign_in_are_worth_a_reading() {
    let readers = Readers::default();
    let id = InstanceId::generate();
    let sight = |version| Sight::of(&status(InstanceState::Running, Some(version)));
    assert!(readers.saw(id, sight("2.1.354")), "it started");
    assert!(!readers.saw(id, sight("2.1.354")), "nothing changed");
    assert!(readers.saw(id, sight("2.1.360")), "another version");
    let signed_in = InstanceStatus {
        signed_in_as: Some("me@example.com".to_owned()),
        ..status(InstanceState::Running, Some("2.1.360"))
    };
    assert!(readers.saw(id, Sight::of(&signed_in)));
    assert!(!readers.saw(id, None), "it stopped");
    assert!(readers.saw(id, Sight::of(&signed_in)), "it started again");
}

#[test]
fn an_update_while_the_account_runs_is_worth_one_reading_however_often_it_is_said() {
    let readers = Readers::default();
    let id = InstanceId::generate();
    let sight = |version| Sight::of(&status(InstanceState::Running, Some(version)));
    let version = || readers.now(id).unwrap().version.unwrap();
    assert!(!readers.said(id, "2.1.354"), "nothing is known of it");
    readers.saw(id, sight("2.1.354"));
    assert!(!readers.said(id, "2.1.354"), "the version it started with");
    assert!(readers.said(id, "2.1.360"));
    assert_eq!(version(), "2.1.360");

    assert!(!readers.said(id, "2.1.360"), "another conversation");
    assert!(!readers.said(id, "2.1.354"), "one from before the update");
    assert!(!readers.saw(id, sight("2.1.354")), "its status goes on");
    assert_eq!(version(), "2.1.360");
    assert!(readers.said(id, "2.1.361"), "and it updated again");
    assert!(!readers.said(id, "2.1.360"));
    assert_eq!(version(), "2.1.361");

    assert!(!readers.saw(id, sight("2.1.361")), "its status heard of it");
    assert!(readers.saw(id, sight("2.1.340")), "held to a version");
    assert_eq!(version(), "2.1.340");
    readers.saw(id, None);
    assert!(!readers.said(id, "2.1.361"), "it does not run");
}

#[test]
fn a_list_is_old_after_twelve_hours_or_when_another_version_said_it() {
    let lists = ClaudeLists::default();
    let id = InstanceId::generate();
    let sight = Sight::of(&status(InstanceState::Running, Some("2.1.354"))).unwrap();
    let now = Timestamp::now();
    assert!(lists.is_old(id, &sight, now), "none was read");
    heard(&lists, id, EnginePlace::Own, "2.1.354");
    assert!(!lists.is_old(id, &sight, now));
    assert!(!lists.is_old(id, &sight, now + SignedDuration::from_hours(11)));
    assert!(lists.is_old(id, &sight, now + SignedDuration::from_hours(13)));
    let updated = Sight {
        version: Some("2.1.360".to_owned()),
        ..sight.clone()
    };
    assert!(lists.is_old(id, &updated, now));
    let with_second = Sight {
        second: Some(None),
        ..sight
    };
    assert!(
        lists.is_old(id, &with_second, now),
        "the second place's own is missing"
    );
}

#[test]
fn whoever_looks_at_an_old_list_starts_one_reading_a_minute() {
    let lists = ClaudeLists::default();
    let id = InstanceId::generate();
    assert_eq!(lists.due(NOT_AGAIN), []);
    let sight = Sight::of(&status(InstanceState::Running, Some("2.1.354"))).unwrap();
    lists.readers.saw(id, Some(sight.clone()));
    assert_eq!(lists.due(NOT_AGAIN), [id]);
    assert_eq!(lists.readers.begin(id), Some((sight, false)));
    assert_eq!(lists.due(NOT_AGAIN), [], "one was just tried");
    assert_eq!(lists.due(Duration::ZERO), [id], "and it failed");
    heard(&lists, id, EnginePlace::Own, "2.1.354");
    assert_eq!(lists.due(Duration::ZERO), []);
}

#[tokio::test(start_paused = true)]
async fn a_reading_that_failed_waits_an_hour_unless_somebody_looks() {
    let lists = ClaudeLists::default();
    let id = InstanceId::generate();
    let later = |minutes| tokio::time::advance(Duration::from_mins(minutes));
    let sight = Sight::of(&status(InstanceState::Running, Some("2.1.354")));
    lists.readers.saw(id, sight);
    lists.readers.begin(id);
    later(2).await;
    assert_eq!(lists.due(NOT_AGAIN), [id], "somebody looks");
    assert_eq!(lists.due(AFTER_FAILURE), []);
    later(58).await;
    assert_eq!(lists.due(AFTER_FAILURE), [id]);

    // It answered, but has no list to give: whoever looks changes nothing.
    lists.readers.begin(id);
    lists.readers.gave_none(id);
    later(59).await;
    assert_eq!(lists.due(NOT_AGAIN), []);
    later(1).await;
    assert_eq!(lists.due(NOT_AGAIN), [id]);
}
