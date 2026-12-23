use cm_chat::conversation::SessionWorktree;
use cm_chat::wire::Ready;
use cm_proto::chat::{ChatImage, ImageType, PermissionModeId};

use super::*;
use crate::chat::launch::claude_args;
use crate::chat::runner::config::{SavedImage, WorktreeBase, WorktreeLaunch};

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const NEXT: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn saved() -> SavedConversation {
    let mut config = RunnerConfig::new(
        LaunchStart::New {
            session: SESSION.into(),
        },
        LaunchChoice {
            mode: Some(PermissionModeId::Plan),
            effort: Some("xhigh".into()),
            ..LaunchChoice::default()
        },
    );
    config.queue = vec![SavedMessage {
        key: "k1".into(),
        text: "第一則\n很長".into(),
        images: vec![SavedImage {
            image: ChatImage {
                id: "img-1".into(),
                media_type: ImageType::Png,
                bytes: 3,
                thumbnail: None,
            },
            stored: "a".repeat(32),
        }],
    }];
    SavedConversation::new(&config)
}

#[test]
fn is_replaced_whole_and_read_back_as_it_was() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut kept = saved();
    save(dir.path(), &kept).unwrap();
    kept.chats.push(NEXT.into());
    kept.is_unseen = true;
    kept.limit = Some(DesktopUsageLimit {
        window: Some("five_hour".into()),
        resets_at: Some(kept.updated_at),
    });
    save(dir.path(), &kept).unwrap();
    assert_eq!(load(dir.path()), Some(kept.clone()));
    let config = kept.resume_config().unwrap();
    assert_eq!((config.queue, config.limit), (kept.queue, kept.limit));
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [FILE], "no staged file is left");
}

#[test]
fn never_makes_the_folder_of_a_host_that_went() {
    let dir = tempfile::TempDir::new().unwrap();
    let gone = dir.path().join("gone");
    assert!(save(&gone, &saved()).is_err());
    assert!(!gone.exists());
    assert_eq!(load(&gone), None);
}

#[test]
fn refuses_what_is_not_a_conversation_it_wrote() {
    let dir = tempfile::TempDir::new().unwrap();
    for broken in [&b"{"[..], b"[]", br#"{"format": 2}"#] {
        std::fs::write(dir.path().join(FILE), broken).unwrap();
        assert_eq!(load(dir.path()), None);
    }
    let mut odd = saved();
    odd.chats = vec!["../x".into()];
    save(dir.path(), &odd).unwrap();
    assert_eq!(load(dir.path()), None);
    let mut odd = saved();
    odd.resume = Some("--dangerously-skip-permissions".into());
    save(dir.path(), &odd).unwrap();
    assert_eq!(
        load(dir.path()),
        None,
        "nothing but session ids reaches a command line"
    );
}

#[test]
fn goes_on_with_the_last_conversation_and_its_queue() {
    let mut kept = saved();
    kept.chats.push(NEXT.into());
    kept.resume = Some(NEXT.into());
    kept.launch.worktree = Some(Default::default());
    let config = kept.resume_config().unwrap();
    assert_eq!(
        config.start,
        LaunchStart::Resume {
            session: NEXT.into()
        }
    );
    assert_eq!(config.chain, [SESSION.to_owned()]);
    assert_eq!(config.launch.mode, Some(PermissionModeId::Plan));
    assert_eq!(config.launch.worktree, None);
    assert_eq!(config.queue, kept.queue);
}

#[test]
fn starts_as_it_first_did_until_something_was_said() {
    let mut kept = saved();
    kept.launch.worktree = Some(Default::default());
    let config = kept.resume_config().unwrap();
    assert_eq!(
        config.start, kept.start,
        "nothing to resume: the same id again"
    );
    assert_eq!(config.launch.worktree, kept.launch.worktree);

    // A fork never resumes the session it came from: only its own, once it has one.
    kept.start = LaunchStart::Fork {
        session: SESSION.into(),
    };
    assert_eq!(kept.resume_config().unwrap().start, kept.start);
    kept.resume = Some(NEXT.into());
    assert_eq!(
        kept.resume_config().unwrap().start,
        LaunchStart::Resume {
            session: NEXT.into()
        }
    );
}

fn from_head() -> WorktreeLaunch {
    WorktreeLaunch {
        base: WorktreeBase::Head,
        sets_base: true,
        ..WorktreeLaunch::default()
    }
}

/// A conversation that left its worktree's name to `claude`, which made one.
fn in_a_made_worktree(start: LaunchStart) -> RunnerConfig {
    let mut config = RunnerConfig::new(
        start,
        LaunchChoice {
            worktree: Some(from_head()),
            ..LaunchChoice::default()
        },
    );
    config.opens_again(SessionWorktree {
        path: "/Users/someone/app/.claude/worktrees/bold-cat".into(),
        name: "bold-cat".into(),
        branch: None,
    });
    config
}

#[test]
fn opens_the_worktree_claude_made_until_something_was_said() {
    let dir = tempfile::TempDir::new().unwrap();
    let config = in_a_made_worktree(LaunchStart::New {
        session: SESSION.into(),
    });
    save(dir.path(), &SavedConversation::new(&config)).unwrap();
    let mut kept = load(dir.path()).unwrap();
    let mut again = kept.resume_config().unwrap();
    assert_eq!(again.start, config.start);
    assert_eq!(
        again.launch.worktree,
        Some(WorktreeLaunch {
            name: Some("bold-cat".into()),
            is_existing: true,
            ..from_head()
        }),
        "from the base it was made from"
    );
    let ready = Ready {
        plugin_dir: None,
        plugin_dirs: Vec::new(),
        rendezvous: "/r.json".into(),
        cli: None,
        marketplace: None,
        claimed: false,
    };
    let args = claude_args(&ready, &again.start, &again.launch, None);
    assert!(
        args.ends_with(&["--worktree".to_owned(), "bold-cat".to_owned()]),
        "{args:?}"
    );
    assert!(again.made_worktree.is_some());
    assert_eq!(
        SavedConversation::new(&again).made_worktree,
        kept.made_worktree,
        "the start after that knows it too"
    );

    again.forget_made_worktree();
    assert_eq!(
        again.launch.worktree,
        Some(from_head()),
        "removed since: another, as first chosen"
    );
    assert_eq!(again.made_worktree, None);

    kept.resume = Some(SESSION.into());
    let resumed = kept.resume_config().unwrap();
    assert_eq!(
        resumed.launch.worktree, None,
        "it finds its worktree by itself"
    );
    assert_eq!(resumed.made_worktree, None);
}

#[test]
fn a_fork_makes_a_worktree_of_its_own_each_time() {
    let fork = in_a_made_worktree(LaunchStart::Fork {
        session: SESSION.into(),
    });
    assert_eq!(fork.launch.worktree, Some(from_head()));
    assert_eq!(fork.made_worktree, None);
}

#[test]
fn a_fork_keeps_neither_the_session_it_came_from_nor_a_stand_in() {
    let config = RunnerConfig::new(
        LaunchStart::Fork {
            session: SESSION.into(),
        },
        LaunchChoice::default(),
    );
    let kept = SavedConversation::new(&config);
    assert!(kept.chats.is_empty(), "its own id comes with its `hello`");
    let dir = tempfile::TempDir::new().unwrap();
    save(dir.path(), &kept).unwrap();
    assert_eq!(load(dir.path()), Some(kept.clone()));
    let again = kept.resume_config().unwrap();
    assert_eq!(
        again.start, kept.start,
        "nothing of its own yet: it forks again"
    );
    assert!(again.chain.is_empty());

    // Once named, its own session is the conversation now, and the one it came from never is.
    let mut named = kept;
    named.chats = vec![NEXT.into()];
    named.resume = Some(NEXT.into());
    let again = named.resume_config().unwrap();
    assert_eq!(
        again.start,
        LaunchStart::Resume {
            session: NEXT.into()
        }
    );
    assert!(again.chain.is_empty());

    let mut new = saved();
    new.chats.clear();
    save(dir.path(), &new).unwrap();
    assert_eq!(load(dir.path()), None, "only a fork may have no id yet");
}

/// What a phone takes a conversation up in: the mode and model it last ran with, kept beside
/// the start's own, whose mode [繼續] still starts from; an older file has only the start's.
#[test]
fn keeps_the_mode_and_model_it_last_ran_with_apart_from_how_it_started() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut kept = saved();
    assert_eq!(
        kept.last_known().mode,
        Some(PermissionModeId::Plan),
        "only the start's"
    );
    kept.last = Some(LaunchChoice {
        mode: Some(PermissionModeId::Auto),
        model: Some("opus".into()),
        ..LaunchChoice::default()
    });
    save(dir.path(), &kept).unwrap();
    let read = load(dir.path()).unwrap();
    let last = read.last_known();
    assert_eq!(last.mode, Some(PermissionModeId::Auto));
    assert_eq!(last.model.as_deref(), Some("opus"));
    assert_eq!(
        last.effort.as_deref(),
        Some("xhigh"),
        "the start's where it said none"
    );
    let again = read.resume_config().unwrap();
    assert_eq!(
        again.launch.mode,
        Some(PermissionModeId::Plan),
        "[繼續] as it started"
    );
    assert_eq!(again.launch.model, None, "it named none: the session's own");
}

/// Such as one that moved to a worktree on the model picked where it began, and was switched since.
#[test]
fn goes_on_with_the_model_picked_last_where_its_start_named_one() {
    let mut kept = saved();
    kept.launch.model = Some("sonnet".into());
    let model = |kept: &SavedConversation| kept.resume_config().unwrap().launch.model;
    assert_eq!(model(&kept).as_deref(), Some("sonnet"));
    kept.last = Some(LaunchChoice {
        mode: Some(PermissionModeId::Plan),
        ..LaunchChoice::default()
    });
    assert_eq!(model(&kept).as_deref(), Some("sonnet"));
    kept.last.as_mut().unwrap().model = Some("opus".into());
    assert_eq!(model(&kept).as_deref(), Some("opus"));
}
