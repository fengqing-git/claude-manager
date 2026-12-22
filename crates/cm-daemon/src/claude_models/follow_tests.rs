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
    lists.readers.all().get_mut(&id).unwrap().read = Some((sight, Instant::now()));
    assert_eq!(lists.due(NOT_AGAIN), [], "one was just tried");
    assert_eq!(lists.due(Duration::ZERO), [id], "and it failed");
    heard(&lists, id, EnginePlace::Own, "2.1.354");
    assert_eq!(lists.due(Duration::ZERO), []);
}
