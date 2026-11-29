use cm_model::InstanceId;

use super::*;

/// Every migration before `0042_work_orders.sql` (there is no 0035).
const BEFORE: usize = 40;

#[test]
fn existing_tasks_get_numbers_by_age_per_main_account() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("state.db");
    let mut conn = Connection::open(&path).unwrap();
    configure(&conn).unwrap();
    migrate(&mut conn, Some(&path), &MIGRATIONS[..BEFORE]).unwrap();
    let (main, other, helper) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    for (slot, id) in (1_i64..).zip([main, other, helper]) {
        conn.execute(
            "INSERT INTO instances (id, slot, name, color, proxy_id, timezone, locale, cpus, \
             memory_mib, disk_gib, share_sessions, sort_order, created_at, updated_at, \
             sync_host_sessions, hardware, lan_access, claude_options) \
             VALUES (?1, ?2, ?3, 'blue', NULL, 'UTC', 'C.UTF-8', 4, 4096, 32, 0, ?2, 0, 0, 0, \
             ?4, 0, '[]')",
            rusqlite::params![
                id.to_string(),
                slot,
                format!("Work{slot}"),
                crate::hardware::encode(&crate::fixture_hardware()),
            ],
        )
        .unwrap();
        crate::browser::insert(&conn, id).unwrap();
    }
    conn.execute(
        "INSERT INTO team_settings (instance_id, enabled) VALUES (?1, 1)",
        [main.to_string()],
    )
    .unwrap();
    // Out of order on purpose: numbers follow the age.
    for (id, leader, state, created, task) in [
        ("tb000", main, "done", 3_000_i64, None),
        ("ta000", main, "paused", 1_000, Some("custom task")),
        ("tc000", other, "working", 2_000, None),
        ("td000", main, "failed", 5_000, None),
    ] {
        conn.execute(
            "INSERT INTO team_jobs (id, leader_id, helper_id, helper_name, title, state, branch, \
             worktree, base, timeout_minutes, task, created_at, updated_at) \
             VALUES (?1, ?2, ?3, 'Work3', 'T', ?4, 'cm/work3/x', '/r/.claude/worktrees/x', \
             'abc', 60, ?5, ?6, ?6)",
            rusqlite::params![
                id,
                leader.to_string(),
                helper.to_string(),
                state,
                task,
                created
            ],
        )
        .unwrap();
    }
    drop(conn);

    let mut store = Store::open(&path).unwrap();
    assert!(backup_path(&path, MIGRATIONS.len()).exists());
    let jobs = store.list_team_jobs().unwrap();
    let find = |id: &str| jobs.iter().find(|job| job.id == id).unwrap();
    assert_eq!(
        ["ta000", "tb000", "td000", "tc000"].map(|id| find(id).number),
        [1, 2, 3, 1]
    );
    assert_eq!(find("tb000").state, "done", "finished tasks stay finished");
    assert_eq!(find("tb000").priority, "normal");
    assert_eq!(find("ta000").rank, 1_000 * 1024);
    assert_eq!(find("ta000").spec.as_deref(), Some("custom task"));
    assert_eq!(find("ta000").eligibility, "{}");
    assert_eq!(find("ta000").depends_on, "[]");
    assert!(store.team_settings(main).unwrap().factory_running);
    assert_eq!(store.take_team_numbers(main, 1).unwrap(), 4);
    assert_eq!(
        store.take_team_numbers(other, 1).unwrap(),
        2,
        "a main account without a settings row continues after its tasks"
    );
}
