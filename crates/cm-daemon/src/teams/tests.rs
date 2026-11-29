//! The teams as the scheduler and 監工 read them, on an in-memory store: assignments, what runs,
//! the change watch, and what [`super::data`] keeps.

use std::collections::HashMap;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_proto::{
    ErrorCode, Event, TeamActivity, TeamActivityWhat, TeamHandoff, TeamHandoffSource,
    TeamMemberRef, TeamMemoryAuthor, TeamRolePreset,
};
use cm_store::{
    NewInstanceRecord, Store, TeamMemberRecord, TeamRecord, TeamRoleRecord, TeamWorkerRecord,
};

use super::*;

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::generate(
                cm_model::HardwareArch::host(),
                [0x11; 32],
                &[],
            )
            .unwrap(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn role(preset: TeamRolePreset, members: &[(InstanceId, u32)]) -> TeamRoleRecord {
    TeamRoleRecord {
        id: preset.id().to_owned(),
        preset: Some(preset.id().to_owned()),
        name: None,
        duty: None,
        avatar: convert::stored_avatar(&preset.default_avatar()),
        model: None,
        effort: None,
        five_hour_switches: None,
        failures_switch: None,
        kinds: None,
        members: members
            .iter()
            .map(|(id, concurrency)| TeamMemberRecord {
                worker: TeamWorkerRecord::Account(*id),
                name: String::new(),
                concurrency: *concurrency,
                model: None,
                effort: None,
            })
            .collect(),
    }
}

fn team(id: &str, created: i64, roles: Vec<TeamRoleRecord>) -> TeamRecord {
    TeamRecord {
        id: id.to_owned(),
        name: Some(id.to_uppercase()),
        from_account: None,
        folders: Vec::new(),
        five_hour_switches: false,
        failures_switch: true,
        failures_before_switch: 3,
        factory_running: true,
        roles,
        dispatch: cm_store::TeamDispatchRecord::default(),
        created_at: Timestamp::from_millisecond(created).unwrap(),
        updated_at: Timestamp::from_millisecond(created).unwrap(),
    }
}

/// Work: 程式設計 ×3 and 運維 ×1 in one team, 測試 ×2 in another.
async fn fixture() -> (Arc<Teams>, EventBus, InstanceId, tempfile::TempDir) {
    let mut store = Store::open_in_memory().unwrap();
    let work = account(&mut store, "Work");
    store
        .create_team(&team(
            "gaaaaa",
            1,
            vec![
                role(TeamRolePreset::Lead, &[]),
                role(TeamRolePreset::Coding, &[(work, 3)]),
                role(TeamRolePreset::Operations, &[(work, 1)]),
            ],
        ))
        .unwrap();
    store
        .create_team(&team(
            "gbbbbb",
            2,
            vec![
                role(TeamRolePreset::Lead, &[]),
                role(TeamRolePreset::Testing, &[(work, 2)]),
            ],
        ))
        .unwrap();
    let events = EventBus::new();
    let folder = tempfile::tempdir().unwrap();
    let teams = Teams::new(StoreHandle::new(store), events.clone(), folder.path());
    teams.load().await;
    (teams, events, work, folder)
}

#[tokio::test]
async fn assignments_list_every_role_with_its_own_concurrency_and_load() {
    let (teams, events, work, _folder) = fixture().await;
    let worker = TeamMemberRef::Account(work);
    let mut announced = events.subscribe();
    let shown = |teams: &Teams| -> Vec<(String, String, u32, u32)> {
        teams
            .assignments(&worker)
            .into_iter()
            .map(|one| (one.team, one.role, one.concurrency, one.running))
            .collect()
    };
    assert_eq!(
        shown(&teams),
        [
            ("gaaaaa".into(), "coding".into(), 3, 0),
            ("gaaaaa".into(), "operations".into(), 1, 0),
            ("gbbbbb".into(), "testing".into(), 2, 0),
        ]
    );
    let key = |team: &str, role: &str| (team.to_owned(), role.to_owned(), worker.clone());
    teams.set_running(
        RunningSource::Tasks,
        HashMap::from([(key("gaaaaa", "coding"), 2), (key("gbbbbb", "testing"), 1)]),
    );
    teams.set_running(
        RunningSource::Goals,
        HashMap::from([(key("gaaaaa", "coding"), 1)]),
    );
    assert_eq!(
        shown(&teams),
        [
            ("gaaaaa".into(), "coding".into(), 3, 3),
            ("gaaaaa".into(), "operations".into(), 1, 0),
            ("gbbbbb".into(), "testing".into(), 2, 1),
        ]
    );
    let mut changed = Vec::new();
    while let Ok(Event::TeamsChanged(team)) = announced.try_recv() {
        changed.push(team.id);
    }
    assert_eq!(
        changed,
        ["gaaaaa", "gbbbbb", "gaaaaa"],
        "only teams whose numbers moved"
    );
    teams.set_running(
        RunningSource::Goals,
        HashMap::from([(key("gaaaaa", "coding"), 1)]),
    );
    assert!(
        announced.try_recv().is_err(),
        "the same numbers say nothing"
    );
    let badges = teams.all_assignments();
    assert_eq!(badges.len(), 1);
    assert_eq!(badges[0].0, worker);
    assert_eq!(badges[0].1.len(), 3);
}

#[tokio::test]
async fn the_watch_moves_on_settings_changes_only() {
    let (teams, _events, work, _folder) = fixture().await;
    let mut watch = teams.subscribe();
    watch.mark_unchanged();
    teams.set_running(
        RunningSource::Tasks,
        HashMap::from([(
            (
                "gaaaaa".into(),
                "coding".into(),
                TeamMemberRef::Account(work),
            ),
            1,
        )]),
    );
    assert!(!watch.has_changed().unwrap());
    let changed = teams
        .change("gaaaaa", |record| {
            record.factory_running = false;
            Ok(())
        })
        .await
        .unwrap();
    assert!(!changed.factory_running);
    assert!(watch.has_changed().unwrap());
    let refused = teams
        .change("gaaaaa", |_| Err(ApiError::invalid_request("no")))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert!(teams.get("gaaaaa").unwrap().factory_running == changed.factory_running);
    assert_eq!(
        teams.change("gzzzzz", |_| Ok(())).await.unwrap_err().code,
        ErrorCode::NotFound
    );
}

#[tokio::test]
async fn memory_written_by_the_lead_is_checked_and_announced() {
    let (teams, events, _work, _folder) = fixture().await;
    let mut announced = events.subscribe();
    let written = data::write_memory(
        teams.store(),
        teams.events(),
        "gaaaaa",
        "Ship on Fridays.".into(),
        0,
        TeamMemoryAuthor::Lead,
    )
    .await
    .unwrap();
    assert_eq!(written.updated_by, Some(TeamMemoryAuthor::Lead));
    assert_eq!(teams.memory("gaaaaa").await.unwrap(), written);
    assert!(matches!(announced.try_recv(), Ok(Event::TeamsMemory(_))));
    let secret = data::write_memory(
        teams.store(),
        teams.events(),
        "gaaaaa",
        "ok\n-----BEGIN OPENSSH PRIVATE KEY-----".into(),
        1,
        TeamMemoryAuthor::Lead,
    )
    .await
    .unwrap_err();
    assert_eq!(secret.param("line"), Some("2"));
}

#[tokio::test]
async fn packs_activity_holds_and_numbers_round_trip() {
    let (teams, events, work, _folder) = fixture().await;
    let store = teams.store();
    assert_eq!(data::handoff(store, "t0001").await.unwrap(), None);
    let pack = TeamHandoff {
        job: "t0001".into(),
        goal: "Fix the tests".into(),
        criteria: None,
        progress: Vec::new(),
        decisions: Vec::new(),
        open_questions: vec!["Which runner?".into()],
        files: Vec::new(),
        branch: "cm/work/t0001".into(),
        base: None,
        last_report: None,
        session: None,
        session_kind: None,
        source: TeamHandoffSource::Checkpoint,
        revision: 4,
        updated_at: Some(Timestamp::from_millisecond(5).unwrap()),
        updated_by: None,
    };
    data::save_handoff(store, &pack).await.unwrap();
    assert_eq!(data::handoff(store, "t0001").await.unwrap(), Some(pack));

    let mut announced = events.subscribe();
    let line = |what: TeamActivityWhat| TeamActivity {
        seq: 0,
        at: Timestamp::from_millisecond(10).unwrap(),
        role: Some("coding".into()),
        job: Some("t0001".into()),
        goal: None,
        worker: None,
        what,
    };
    let added = data::append_activity(
        store,
        teams.events(),
        "gaaaaa",
        vec![
            line(TeamActivityWhat::Started),
            line(TeamActivityWhat::Accepted),
        ],
    )
    .await
    .unwrap();
    assert_eq!(
        added.iter().map(|entry| entry.seq).collect::<Vec<_>>(),
        [1, 2]
    );
    let Ok(Event::TeamsActivity(batch)) = announced.try_recv() else {
        panic!("an activity event")
    };
    assert_eq!(batch.entries, added);
    let page = data::activity_page(store, "gaaaaa", None, Some(1))
        .await
        .unwrap();
    assert_eq!(page.entries, added[1..]);
    assert!(page.has_earlier);
    let older = data::activity_page(store, "gaaaaa", Some(2), None)
        .await
        .unwrap();
    assert_eq!(older.entries, added[..1]);
    assert!(!older.has_earlier);

    let worker = TeamMemberRef::Account(work);
    assert!(data::set_hold(store, &worker, true).await.unwrap());
    assert_eq!(
        data::holds(store).await.unwrap(),
        std::slice::from_ref(&worker)
    );
    assert!(data::set_hold(store, &worker, false).await.unwrap());
    assert!(data::holds(store).await.unwrap().is_empty());

    assert_eq!(
        data::take_task_numbers(store, "gbbbbb", 2).await.unwrap(),
        1
    );
    assert_eq!(
        data::take_task_numbers(store, "gbbbbb", 1).await.unwrap(),
        3
    );
    let policy = data::review_policy(store, "gbbbbb").await.unwrap();
    assert_eq!(policy.check_rounds, 3);
    assert_eq!(data::check(store, "gbbbbb", "/repo").await.unwrap(), None);
}

#[tokio::test]
async fn pictures_are_limited_per_minute() {
    let (teams, _events, _work, _folder) = fixture().await;
    for _ in 0..UPLOADS_PER_MINUTE {
        assert!(teams.take_upload());
    }
    assert!(!teams.take_upload());
}

#[test]
fn a_task_keeps_its_place_through_the_store() {
    let place = cm_proto::TeamJobPlace {
        team: "gaaaaa".into(),
        role: Some("coding".into()),
        goal: Some("oaaaaa".into()),
        progress: None,
        handovers: 2,
        is_legacy: false,
        work: None,
        placement: None,
        flow: cm_proto::TeamJobFlow::default(),
    };
    let stored = convert::stored_place(Some(&place));
    assert_eq!(
        (
            stored.team.as_deref(),
            stored.role.as_deref(),
            stored.goal.as_deref()
        ),
        (Some("gaaaaa"), Some("coding"), Some("oaaaaa"))
    );
    assert_eq!((stored.is_legacy, stored.handovers), (false, 2));
    let none = convert::stored_place(None);
    assert_eq!((none.team, none.handovers), (None, 0));
}
