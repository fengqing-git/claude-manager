use super::super::runner::config::{LaunchChoice, RunnerConfig};
use super::*;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn account(n: u8) -> InstanceId {
    InstanceId::from(uuid::Uuid::from_bytes([n; 16]))
}

fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

/// A host folder whose `conversation.json` started as `start` in `mode`.
fn kept(
    dir: &tempfile::TempDir,
    instance: InstanceId,
    created: i64,
    start: LaunchStart,
    mode: Option<PermissionModeId>,
    parent: Option<&str>,
) -> KeptTab {
    let folder = dir.path().join(format!("host-{created}"));
    std::fs::create_dir_all(&folder).unwrap();
    let mut config = RunnerConfig::new(
        start,
        LaunchChoice {
            mode,
            ..LaunchChoice::default()
        },
    );
    config.parent = parent.map(str::to_owned);
    persist::save(&folder, &SavedConversation::new(&config)).unwrap();
    KeptTab {
        instance,
        created_at: at(created),
        folder,
    }
}

fn new_one() -> LaunchStart {
    LaunchStart::New {
        session: SESSION.to_owned(),
    }
}

#[test]
fn the_newest_tab_that_started_a_new_conversation_names_the_mode() {
    let dir = tempfile::TempDir::new().unwrap();
    let (work, home) = (account(1), account(2));
    let tabs = vec![
        kept(&dir, work, 1, new_one(), Some(PermissionModeId::Plan), None),
        kept(
            &dir,
            work,
            3,
            new_one(),
            Some(PermissionModeId::AcceptEdits),
            None,
        ),
        kept(&dir, work, 2, new_one(), Some(PermissionModeId::Auto), None),
        // Newer, but none of them started new on its own.
        kept(
            &dir,
            work,
            4,
            LaunchStart::Resume {
                session: SESSION.to_owned(),
            },
            Some(PermissionModeId::Bypass),
            None,
        ),
        kept(
            &dir,
            work,
            5,
            LaunchStart::Fork {
                session: SESSION.to_owned(),
            },
            Some(PermissionModeId::Bypass),
            None,
        ),
        kept(
            &dir,
            work,
            6,
            new_one(),
            Some(PermissionModeId::Bypass),
            Some(SESSION),
        ),
        kept(&dir, home, 1, new_one(), None, None),
    ];
    let mut empty = KeptTab {
        instance: account(3),
        created_at: at(9),
        folder: dir.path().join("nothing-kept"),
    };
    std::fs::create_dir_all(&empty.folder).unwrap();
    empty.created_at = at(9);
    let mut all = tabs;
    all.push(empty);
    let modes = newest_modes(all);
    assert_eq!(modes.get(&work), Some(&Some(PermissionModeId::AcceptEdits)));
    assert_eq!(
        modes.get(&home),
        Some(&None),
        "its newest tab named none: as after a start"
    );
    assert!(!modes.contains_key(&account(3)), "a host that kept nothing");
}
