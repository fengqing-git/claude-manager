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
        sign_in_kind: None,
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
        InstanceState::Moving {
            to: "/Volumes/T7/Claude Manager Linux".into(),
            stage: cm_proto::DiskMoveStage::Confirming,
            stages: Vec::new(),
        },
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
            desktop_sign_in: None,
            terminal_sign_in: None,
            api_key: None,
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

#[tokio::test(start_paused = true)]
async fn an_old_list_is_read_once_a_minute_at_most_however_many_look_at_it() {
    let lists = ClaudeLists::default();
    let id = InstanceId::generate();
    assert_eq!(lists.due(), []);
    let sight = Sight::of(&status(InstanceState::Running, Some("2.1.354"))).unwrap();
    lists.readers.saw(id, Some(sight.clone()));
    assert_eq!(lists.due(), [id]);
    assert_eq!(lists.readers.begin(id), Some((sight, false)));
    assert_eq!(lists.due(), [], "one was just tried");
    tokio::time::advance(NOT_AGAIN).await;
    assert_eq!(lists.due(), [id], "and it failed");
    heard(&lists, id, EnginePlace::Own, "2.1.354");
    assert_eq!(lists.due(), []);
}

#[tokio::test(start_paused = true)]
async fn only_an_answer_without_a_list_is_left_alone_for_an_hour() {
    let lists = ClaudeLists::default();
    let id = InstanceId::generate();
    let later = |minutes| tokio::time::advance(Duration::from_mins(minutes));
    let sight = Sight::of(&status(InstanceState::Running, Some("2.1.354")));
    lists.readers.saw(id, sight);
    let nothing = || Unread::from("it took too long".to_owned());
    let none = || Unread {
        why: "its answer lists no models".to_owned(),
        is_answer: true,
    };
    // Claude Code said nothing, as one that is slow to start, be it at one of two sign-ins: the
    // next look at the lists' age tries it again.
    for unread in [vec![nothing()], vec![none(), nothing()]] {
        lists.readers.begin(id);
        lists.readers.ended(id, &unread);
        tokio::time::advance(TICK).await;
        assert_eq!(lists.due(), [id], "{unread:?}");
    }

    // It answered, but has no list to give: whoever looks changes nothing.
    lists.readers.begin(id);
    lists.readers.ended(id, &[none()]);
    later(59).await;
    assert_eq!(lists.due(), []);
    later(1).await;
    assert_eq!(lists.due(), [id]);
}

#[test]
fn a_reading_that_waited_for_another_knows_that_one_read_all() {
    let lists = ClaudeLists::default();
    let id = InstanceId::generate();
    let now = Timestamp::now();
    let sight = Sight::of(&status(InstanceState::Running, Some("2.1.354"))).unwrap();
    lists.readers.saw(id, Some(sight.clone()));
    assert_eq!(lists.readers.begin(id), Some((sight.clone(), false)));
    heard(&lists, id, EnginePlace::Own, "2.1.354");
    // The account started and somebody opened its menu at once: two readings, one after the other.
    assert_eq!(lists.readers.begin(id), Some((sight.clone(), true)));
    assert!(!lists.is_old(id, &sight, now), "so nothing is read again");

    // Signed in as somebody else meanwhile, what was read is not theirs.
    let another = Sight {
        own: Some("me@example.com".to_owned()),
        ..sight
    };
    lists.readers.saw(id, Some(another.clone()));
    assert_eq!(lists.readers.begin(id), Some((another, false)));
}
