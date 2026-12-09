use cm_model::InstanceId;
use pretty_assertions::assert_eq;

use super::*;
use crate::{TeamCheckRecord, TeamReviewPolicyRecord, TeamWorkerRecord};

/// Every migration before `0057_role_teams.sql` (there is no 0035, and two 0049).
const BEFORE: usize = 56;
/// Every migration before `0059_member_choices.sql`.
const BEFORE_MEMBER_CHOICES: usize = 58;

fn insert_account(conn: &Connection, slot: i64, name: &str, task_limit: Option<u32>) -> InstanceId {
    let id = InstanceId::generate();
    conn.execute(
        "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
         memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
         sync_host_sessions, hardware, lan_access, claude_options, task_limit) \
         VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, ?2, 0, 0, 0, \
         ?4, 0, '[]', ?5)",
        rusqlite::params![
            id.to_string(),
            slot,
            name,
            crate::hardware::encode(&crate::fixture_hardware()),
            task_limit,
        ],
    )
    .unwrap();
    crate::browser::insert(conn, id).unwrap();
    id
}

fn insert_job(conn: &Connection, id: &str, leader: InstanceId, helper: InstanceId, state: &str) {
    let number: i64 = conn
        .query_row(
            "SELECT 1 + COALESCE(MAX(number), 0) FROM team_jobs WHERE leader_id = ?1",
            [leader.to_string()],
            |row| row.get(0),
        )
        .unwrap();
    conn.execute(
        "INSERT INTO team_jobs (id, leader_id, helper_id, helper_name, title, state, \
         timeout_minutes, created_at, updated_at, number, rank) \
         VALUES (?1, ?2, ?3, 'Helper', 'T', ?4, 240, ?5, ?5, ?5, ?5)",
        rusqlite::params![id, leader.to_string(), helper.to_string(), state, number],
    )
    .unwrap();
}

fn members(team: &crate::TeamRecord, role: &str) -> Vec<(TeamWorkerRecord, u32)> {
    team.roles
        .iter()
        .find(|found| found.id == role)
        .unwrap()
        .members
        .iter()
        .map(|member| (member.worker.clone(), member.concurrency))
        .collect()
}

/// Two accounts with collaboration on and one with only old tasks each become a team: twelve
/// preset roles, the account as 駕駛員, its helpers and agents in 程式設計 with the old capacity,
/// its factory switch, review policy and check commands, and its tasks as old records.
#[test]
fn accounts_with_collaboration_or_old_tasks_become_teams() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    let work = insert_account(&conn, 1, "Work", None);
    let personal = insert_account(&conn, 2, "Personal", None);
    let lucky = insert_account(&conn, 3, "Lucky", Some(5));
    let spare = insert_account(&conn, 4, "Spare", None);
    let old = insert_account(&conn, 5, "Old", None);
    conn.execute(
        "INSERT INTO host_agents (id, name, kind, program, concurrency, created_at) \
         VALUES ('a7k2', 'Codex', 'codex', '/usr/local/bin/codex', 3, 0)",
        [],
    )
    .unwrap();
    for (account, enabled, factory, rounds, minutes, tasks, next) in [
        (work, 1, 0, 5, 0, 12, 9),
        (personal, 1, 1, 3, 30, 5, 1),
        (old, 0, 0, 7, 60, 9, 1),
    ] {
        conn.execute(
            "INSERT INTO team_settings (instance_id, enabled, factory_running, check_rounds, \
             digest_minutes, digest_tasks, next_number) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                account.to_string(),
                enabled,
                factory,
                rounds,
                minutes,
                tasks,
                next
            ],
        )
        .unwrap();
    }
    for (leader, helper, position) in [(work, lucky, 0), (work, spare, 1), (personal, work, 0)] {
        conn.execute(
            "INSERT INTO team_helpers (instance_id, helper_id, position) VALUES (?1, ?2, ?3)",
            rusqlite::params![leader.to_string(), helper.to_string(), position],
        )
        .unwrap();
    }
    // Old turned collaboration off long ago; its list stayed.
    conn.execute(
        "INSERT INTO team_helpers (instance_id, helper_id, position) VALUES (?1, ?2, 0)",
        rusqlite::params![old.to_string(), lucky.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO team_agents (instance_id, agent_id, position) VALUES (?1, 'a7k2', 0)",
        [work.to_string()],
    )
    .unwrap();
    for (leader, folder) in [(work, "/repo"), (old, "/old")] {
        conn.execute(
            "INSERT INTO team_projects (leader_id, folder, check_command, check_timeout_minutes) \
             VALUES (?1, ?2, 'just test', 15)",
            rusqlite::params![leader.to_string(), folder],
        )
        .unwrap();
    }
    insert_job(&conn, "w0001", work, lucky, "done");
    insert_job(&conn, "w0002", work, spare, "working");
    insert_job(&conn, "o0001", old, lucky, "review");
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let teams = store.list_teams().unwrap();
    let ids: Vec<&str> = teams.iter().map(|team| team.id.as_str()).collect();
    assert_eq!(ids, ["g00001", "g00002", "g00003"], "Spare has no team");
    let accounts: Vec<Option<InstanceId>> = teams.iter().map(|team| team.from_account).collect();
    assert_eq!(accounts, [Some(work), Some(personal), Some(old)]);
    for team in &teams {
        assert_eq!(team.name, None, "called after its account");
        assert!(team.folders.is_empty());
        let roles: Vec<(&str, Option<&str>, &str)> = team
            .roles
            .iter()
            .map(|role| {
                (
                    role.id.as_str(),
                    role.preset.as_deref(),
                    role.avatar.as_str(),
                )
            })
            .collect();
        let presets: Vec<(&str, Option<&str>, &str)> = crate::PRESET_AVATARS
            .iter()
            .map(|(id, avatar)| (*id, Some(*id), *avatar))
            .collect();
        assert_eq!(roles, presets);
        assert!(team.roles.iter().all(|role| role.name.is_none()
            && role.duty.is_none()
            && role.model.is_none()
            && role.five_hour_switches.is_none()));
        assert_eq!(
            (
                team.five_hour_switches,
                team.failures_switch,
                team.failures_before_switch
            ),
            (false, true, 3)
        );
    }
    let [work_team, personal_team, old_team] = <[_; 3]>::try_from(teams).unwrap();
    assert_eq!(
        members(&work_team, "lead"),
        [(TeamWorkerRecord::Account(work), 2)]
    );
    assert_eq!(
        members(&work_team, "coding"),
        [
            (TeamWorkerRecord::Account(lucky), 5),
            (TeamWorkerRecord::Account(spare), 2),
            (TeamWorkerRecord::Agent("a7k2".to_owned()), 3),
        ]
    );
    assert_eq!(
        work_team.roles[5].members[0].name, "Lucky",
        "members read with their names"
    );
    assert!(members(&work_team, "testing").is_empty());
    assert_eq!(
        members(&personal_team, "coding"),
        [(TeamWorkerRecord::Account(work), 2)]
    );
    assert_eq!(
        members(&old_team, "lead"),
        [(TeamWorkerRecord::Account(old), 2)]
    );
    assert_eq!(
        members(&old_team, "coding"),
        [(TeamWorkerRecord::Account(lucky), 5)]
    );

    assert!(!work_team.factory_running);
    assert!(personal_team.factory_running);
    assert!(
        old_team.factory_running,
        "nothing of a turned-off setting but its members"
    );
    assert_eq!(
        store.teams_review_policy("g00001").unwrap(),
        TeamReviewPolicyRecord {
            check_rounds: 5,
            digest_minutes: 0,
            digest_tasks: 12,
        }
    );
    assert_eq!(
        store.teams_review_policy("g00003").unwrap(),
        TeamReviewPolicyRecord::default()
    );
    assert_eq!(
        store.teams_checks("g00001").unwrap(),
        [TeamCheckRecord {
            team: "g00001".to_owned(),
            folder: "/repo".to_owned(),
            check_command: Some("just test".to_owned()),
            check_timeout_minutes: 15,
        }]
    );
    assert!(store.teams_checks("g00003").unwrap().is_empty());
    assert_eq!(
        store
            .team_project(work, "/repo")
            .unwrap()
            .unwrap()
            .check_timeout_minutes,
        15,
        "the old settings stay for the old tasks"
    );
    assert!(store.team_settings(work).unwrap().enabled);

    let jobs = store.list_team_jobs().unwrap();
    let place = |id: &str| {
        let job = jobs.iter().find(|job| job.id == id).unwrap();
        (
            job.team.clone(),
            job.role.clone(),
            job.is_legacy,
            job.handovers,
        )
    };
    assert_eq!(place("w0001"), (Some("g00001".to_owned()), None, true, 0));
    assert_eq!(place("w0002"), (Some("g00001".to_owned()), None, true, 0));
    assert_eq!(place("o0001"), (Some("g00003".to_owned()), None, true, 0));
    assert_eq!(store.take_team_task_numbers("g00001", 2).unwrap(), 9);
    assert_eq!(store.take_team_task_numbers("g00001", 1).unwrap(), 11);
    assert_eq!(
        store.take_team_task_numbers("g00003", 1).unwrap(),
        2,
        "after its old tasks"
    );

    // Lucky goes: its old tasks go with it, as before; its assignments go too.
    store.delete_instance(lucky, false).unwrap();
    let left: Vec<String> = store
        .list_team_jobs()
        .unwrap()
        .into_iter()
        .map(|job| job.id)
        .collect();
    assert_eq!(left, ["w0002"]);
    let work_team = store.team("g00001").unwrap().unwrap();
    assert_eq!(
        members(&work_team, "coding"),
        [
            (TeamWorkerRecord::Account(spare), 2),
            (TeamWorkerRecord::Agent("a7k2".to_owned()), 3),
        ]
    );
    // Old goes: its team stays, named first so it keeps one.
    assert_eq!(
        store.name_teams_of_account(old, "Old 的團隊").unwrap(),
        ["g00003"]
    );
    store.delete_instance(old, false).unwrap();
    let old_team = store.team("g00003").unwrap().unwrap();
    assert_eq!(old_team.from_account, None);
    assert_eq!(old_team.name.as_deref(), Some("Old 的團隊"));
    assert!(members(&old_team, "lead").is_empty());
}

/// A database without accounts gets no team.
#[test]
fn an_empty_database_has_no_teams() {
    let store = Store::open_in_memory().unwrap();
    assert!(store.list_teams().unwrap().is_empty());
}

/// `0059_member_choices.sql`: assignments from before follow their roles; a task that never
/// ran keeps what it asked for, one that ran follows the settings from its next run; and the
/// new columns keep what they are given.
#[test]
fn assignments_and_tasks_from_before_member_choices_follow_their_roles() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE_MEMBER_CHOICES]).unwrap();
    let work = insert_account(&conn, 1, "Work", None);
    conn.execute(
        "INSERT INTO teams (id, name, created_at, updated_at) VALUES ('gaaaaa', 'App', 0, 0)",
        [],
    )
    .unwrap();
    for (position, role) in [(0_i64, "lead"), (1, "coding")] {
        conn.execute(
            "INSERT INTO team_roles (team_id, id, preset, avatar, model, effort, position) \
             VALUES ('gaaaaa', ?1, ?1, '{}', 'opus', 'high', ?2)",
            rusqlite::params![role, position],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO team_members (team_id, role_id, instance_id, concurrency, position) \
             VALUES ('gaaaaa', ?1, ?2, 2, 0)",
            rusqlite::params![role, work.to_string()],
        )
        .unwrap();
    }
    insert_job(&conn, "t0001", work, work, "queued");
    insert_job(&conn, "t0002", work, work, "paused");
    conn.execute(
        "UPDATE team_jobs SET team_id = 'gaaaaa', role_id = 'coding', model = 'sonnet', \
         effort = 'low'",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE team_jobs SET model = 'claude-opus-5-5', run_started_at = 7 WHERE id = 't0002'",
        [],
    )
    .unwrap();
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let mut team = store.team("gaaaaa").unwrap().unwrap();
    for role in &team.roles {
        assert_eq!(
            role.model.as_deref(),
            Some("opus"),
            "the role keeps its own"
        );
        assert_eq!(
            (
                role.members[0].model.as_deref(),
                role.members[0].effort.as_deref()
            ),
            (None, None),
            "{}: follows its role",
            role.id
        );
    }
    let jobs = store.list_team_jobs().unwrap();
    let asked = |id: &str| {
        let job = jobs.iter().find(|job| job.id == id).unwrap();
        (
            job.model.clone(),
            job.asked_model.clone(),
            job.asked_effort.clone(),
        )
    };
    let some = |text: &str| Some(text.to_owned());
    assert_eq!(
        asked("t0001"),
        (some("sonnet"), some("sonnet"), some("low")),
        "never ran: what it holds is what it asked for"
    );
    assert_eq!(
        asked("t0002"),
        (some("claude-opus-5-5"), None, None),
        "ran: what it holds is what it ran on"
    );

    team.roles[1].members[0].model = some("haiku");
    team.roles[1].members[0].effort = some("max");
    store.save_team(&team).unwrap();
    let read = store.team("gaaaaa").unwrap().unwrap();
    assert_eq!(read.roles[1].members[0].model.as_deref(), Some("haiku"));
    assert_eq!(read.roles[1].members[0].effort.as_deref(), Some("max"));
    assert_eq!(read.roles[0].members[0].model, None);
}
