use super::*;

const FOLDER: &str = "/Users/someone/app";

fn status(path: &str, name: &str, is_managed: bool) -> wire::SessionWorktree {
    wire::SessionWorktree {
        path: path.into(),
        name: name.into(),
        branch: Some(format!("worktree-{name}")),
        is_managed,
        changes: None,
        insertions: None,
        deletions: None,
        ahead: None,
    }
}

fn launched(name: Option<&str>) -> Option<WorktreeLaunch> {
    Some(WorktreeLaunch {
        name: name.map(str::to_owned),
        ..WorktreeLaunch::default()
    })
}

#[tokio::test(start_paused = true)]
async fn asks_the_bridge_and_announces_a_worktree_it_started_in_once() {
    let mut follow = WorktreeFollow::new(FOLDER, launched(Some("feat")));
    let path = format!("{FOLDER}/.claude/worktrees/feat");
    follow.reported(&path, Instant::now());
    assert_eq!(follow.next(Instant::now()).as_deref(), Some(path.as_str()));
    follow.asked("w-1".into(), Instant::now());
    follow.answered("w-0", Some(&status(&path, "feat", true)));
    assert!(follow.take_facts().is_empty(), "a stale answer");
    follow.answered("w-1", Some(&status(&path, "feat", true)));
    let facts = follow.take_facts();
    assert!(matches!(&facts[0], Fact::Worktree(Some(worktree)) if worktree.name == "feat"));
    assert!(matches!(
        &facts[1],
        Fact::StartedInWorktree { change: WorktreeChange::Created, name, .. } if name == "feat"
    ));
    follow.reported(&format!("{path}/src"), Instant::now());
    assert_eq!(follow.due(), None, "still in the same worktree");
    follow.reported(FOLDER, Instant::now());
    assert!(matches!(
        follow.take_facts().as_slice(),
        [Fact::Worktree(None)]
    ));
    assert_eq!(follow.name(), None);
}

#[tokio::test(start_paused = true)]
async fn guesses_from_the_launch_when_the_bridge_is_slow_and_asks_again() {
    let mut follow = WorktreeFollow::new(FOLDER, launched(None));
    let path = format!("{FOLDER}/.claude/worktrees/bold-cat");
    follow.reported(&format!("{path}/src"), Instant::now());
    let asked = follow.next(Instant::now()).unwrap();
    follow.asked("w-1".into(), Instant::now());
    assert_eq!(follow.next(Instant::now()), None, "not due yet");
    tokio::time::advance(ANSWER_WAIT).await;
    assert_eq!(follow.next(Instant::now()), None);
    let facts = follow.take_facts();
    assert!(matches!(&facts[0], Fact::Worktree(Some(worktree)) if worktree.path == path));
    assert!(matches!(&facts[1], Fact::StartedInWorktree { .. }));
    tokio::time::advance(Duration::from_millis(RETRY_MS[0])).await;
    assert_eq!(follow.next(Instant::now()), Some(asked));
    follow.asked("w-2".into(), Instant::now());
    follow.answered("w-2", Some(&status(&path, "bold-cat", true)));
    let facts = follow.take_facts();
    assert_eq!(facts.len(), 1, "announced once: {facts:?}");
}

#[tokio::test(start_paused = true)]
async fn claims_no_worktree_for_a_session_not_launched_in_one() {
    let mut follow = WorktreeFollow::new(FOLDER, None);
    follow.reported(&format!("{FOLDER}/.claude/worktrees/x"), Instant::now());
    follow.next(Instant::now()).unwrap();
    follow.asked("w-1".into(), Instant::now());
    tokio::time::advance(ANSWER_WAIT).await;
    follow.next(Instant::now());
    assert!(matches!(
        follow.take_facts().as_slice(),
        [Fact::Worktree(None)]
    ));
    for _ in 0..RETRY_MS.len() {
        let due = follow.due().unwrap();
        tokio::time::advance(due - Instant::now()).await;
        assert!(follow.next(Instant::now()).is_some());
        follow.asked("w-n".into(), Instant::now());
        tokio::time::advance(ANSWER_WAIT).await;
        follow.next(Instant::now());
    }
    assert_eq!(follow.due(), None, "it gives up after the last retry");
}

#[test]
fn names_paths_as_linux_does() {
    assert_eq!(guest_folder("/Users/a").as_deref(), Some("/Users/a"));
    assert_eq!(
        guest_folder(r"C:\Users\a\proj").as_deref(),
        Some("/mnt/cm-host/c/Users/a/proj")
    );
    assert_eq!(
        guest_folder(r"\\?\D:\x").as_deref(),
        Some("/mnt/cm-host/d/x")
    );
    assert_eq!(guest_folder(r"C:\a\..\b"), None);
    assert_eq!(
        guest_path("src/../lib", "/Users/a").as_deref(),
        Some("/Users/a/lib")
    );
    assert_eq!(guest_path("~/x", "/Users/a"), None);
    assert_eq!(guest_path("/../..", "/Users/a"), None);
    assert_eq!(
        launched_worktree(
            "/r/.claude/worktrees/a/.claude/worktrees/b/x",
            "/r/.claude/worktrees/a",
            None
        ),
        Some((
            "/r/.claude/worktrees/a/.claude/worktrees/b".into(),
            "b".into()
        ))
    );
    assert_eq!(
        launched_worktree("/r/.claude/worktrees/a", "/r", Some("b")),
        None
    );
    assert!(is_in("/a/b/c", "/a/b/") && !is_in("/a/bc", "/a/b"));
}
