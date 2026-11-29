//! `team.clean` on a slow shared folder, through the tools: files moved aside first and
//! deleted after, checked once more where they are and where they were; what a clean-up that
//! stopped part way left aside goes back before the task runs again, or goes once git forgets
//! its worktree; and nothing runs a task while its worktree is being cleaned up.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{TeamJobState, TeamNoteKind, TeamSpeaker};
use serde_json::json;

use super::{Fixture, fixture, result};
use crate::team::clean::CLEANING;
use crate::team::jobs::Refusal;

fn refusal(refused: Refusal) -> String {
    match refused {
        Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. } => reason,
        Refusal::Unknown => panic!("the task is known"),
    }
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

impl Fixture {
    /// A task that reported, its worktree holding a file and a `.git`, as git makes it.
    async fn reported(&mut self) -> (String, PathBuf) {
        let (job, claude) = self.started(json!({})).await;
        claude.say(result("## Done\nIt", false)).await;
        claude.exit(0).await;
        self.until(&job, |job| job.state == TeamJobState::Review)
            .await;
        *self.linux.is_worktree_clean.lock().unwrap() = true;
        let worktree = PathBuf::from(self.team.job(&job).unwrap().worktree);
        std::fs::write(worktree.join(".git"), "gitdir: ../../../.git/worktrees/x\n").unwrap();
        std::fs::create_dir_all(worktree.join("src")).unwrap();
        std::fs::write(worktree.join("src/a.rs"), "a\n").unwrap();
        (job, worktree)
    }

    fn worktrees_folder(&self) -> PathBuf {
        self.repo.join(".claude/worktrees")
    }

    /// The `sh -c` scripts run since `from`, by the tag they start with.
    fn scripts_since(&self, from: usize) -> Vec<(String, Vec<String>)> {
        self.linux.programs.lock().unwrap()[from..]
            .iter()
            .filter(|(_, argv, _)| argv.first().is_some_and(|program| program == "sh"))
            .filter_map(|(_, argv, _)| {
                let tag = argv.get(2)?.lines().next()?.strip_prefix("# cm-aside ")?;
                Some((tag.to_owned(), argv[4..].to_vec()))
            })
            .collect()
    }
}

#[tokio::test]
async fn cleaning_moves_the_files_aside_and_has_git_remove_what_is_left() {
    let mut fixture = fixture().await;
    let (job, worktree) = fixture.reported().await;
    let place = worktree.display().to_string();

    // Something was written in the worktree after it was first looked at.
    *fixture.linux.aside_status.lock().unwrap() = Some("?? late.txt\n".into());
    let before = fixture.linux.programs.lock().unwrap().len();
    let refused = refusal(fixture.team.clean(&job, false, false).await.unwrap_err());
    assert!(refused.contains("not committed"), "{refused}");
    assert_eq!(
        fixture.linux.worktrees.lock().unwrap().len(),
        1,
        "still there"
    );
    assert_eq!(names(&worktree), [".git", "src"], "everything is back");
    let scripts = fixture.scripts_since(before);
    let tags: Vec<&str> = scripts.iter().map(|(tag, _)| tag.as_str()).collect();
    assert_eq!(tags, ["set", "back"], "{scripts:?}");
    let aside = scripts[0].1[1].clone();
    let name = format!(
        ".cm-task-aside.{}.",
        worktree.file_name().unwrap().to_str().unwrap()
    );
    assert!(
        aside.starts_with(&fixture.worktrees_folder().join(&name).display().to_string()),
        "named after its worktree: {aside}"
    );
    assert_eq!(scripts[1].1[..2], [aside, place.clone()]);
    assert!(
        fixture
            .linux
            .git()
            .iter()
            .all(|args| !args.starts_with(&["worktree".to_owned(), "remove".to_owned()])),
        "git removed nothing"
    );
    assert!(
        !fixture.team.board().get(&job).unwrap().is_cleaning,
        "no longer being cleaned up"
    );

    *fixture.linux.aside_status.lock().unwrap() = None;
    let before = fixture.linux.programs.lock().unwrap().len();
    assert!(
        fixture
            .team
            .clean(&job, false, false)
            .await
            .unwrap()
            .cleaned
    );
    let tags: Vec<String> = fixture
        .scripts_since(before)
        .into_iter()
        .map(|(tag, _)| tag)
        .collect();
    assert_eq!(tags, ["set", "left", "clear"]);
    let ran = fixture.linux.git();
    assert!(
        ran.iter()
            .any(|args| *args == ["worktree", "remove", "--force", place.as_str()]),
        "{ran:?}"
    );
    assert!(fixture.linux.worktrees.lock().unwrap().is_empty());
    assert!(!fixture.team.board().get(&job).unwrap().is_cleaning);
}

#[tokio::test]
async fn files_written_into_the_worktree_after_it_was_set_aside_keep_it_unless_forced() {
    let mut fixture = fixture().await;
    let (job, worktree) = fixture.reported().await;
    *fixture.linux.left_after_aside.lock().unwrap() = Some("late.txt\n".into());
    let refused = refusal(fixture.team.clean(&job, false, false).await.unwrap_err());
    assert!(refused.contains("not committed"), "{refused}");
    assert_eq!(
        fixture.linux.worktrees.lock().unwrap().len(),
        1,
        "still there"
    );
    assert_eq!(names(&worktree), [".git", "src"], "everything is back");

    assert!(fixture.team.clean(&job, false, true).await.unwrap().cleaned);
    assert!(
        fixture.linux.worktrees.lock().unwrap().is_empty(),
        "forced, it goes"
    );
}

#[tokio::test]
async fn files_a_stopped_clean_up_left_aside_go_back_before_the_task_runs_again() {
    let mut fixture = fixture().await;
    let (job, worktree) = fixture.reported().await;
    let name = worktree.file_name().unwrap().to_str().unwrap().to_owned();
    // Linux stopped after the files were moved aside: only `.git` is left in the worktree.
    let folder = fixture.worktrees_folder();
    let left = folder.join(format!(".cm-task-aside.{name}.0a1b2c3d4e5f"));
    std::fs::create_dir_all(&left).unwrap();
    std::fs::rename(worktree.join("src"), left.join("src")).unwrap();
    // Gone from git: what a removal that got that far left.
    let gone = folder.join(".cm-task-aside.cm-lucky-t9999.0a1b2c3d4e5f");
    std::fs::create_dir_all(gone.join("src")).unwrap();
    // Claude Desktop's own, which it looks after.
    let desktop = folder.join(".cm-removing-0a1b2c3d4e5f");
    std::fs::create_dir_all(&desktop).unwrap();

    fixture.team.reply(&job, "more".into()).await.unwrap();
    let claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(
        names(&worktree),
        [".git", "src"],
        "back before it works there"
    );
    assert!(!left.exists());
    assert!(gone.exists(), "a run only puts back its own");
    claude.say(result("## Done\nAgain", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;

    // The next clean-up in the repository deletes what git no longer lists.
    assert!(fixture.team.clean(&job, false, true).await.unwrap().cleaned);
    for _ in 0..200 {
        if !gone.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!gone.exists(), "its worktree is gone, so it goes");
    assert!(desktop.exists(), "Claude Desktop's folder is left to it");
}

#[tokio::test]
async fn files_that_cannot_go_back_are_noted_and_the_task_does_not_run_without_them() {
    let mut fixture = fixture().await;
    let (job, worktree) = fixture.reported().await;
    let name = worktree.file_name().unwrap().to_str().unwrap().to_owned();
    let left = fixture
        .worktrees_folder()
        .join(format!(".cm-task-aside.{name}.0a1b2c3d4e5f"));
    std::fs::create_dir_all(&left).unwrap();
    std::fs::rename(worktree.join("src"), left.join("src")).unwrap();
    *fixture.linux.is_put_back_refused.lock().unwrap() = true;

    fixture.team.reply(&job, "more".into()).await.unwrap();
    fixture
        .until(&job, |job| job.state == TeamJobState::Failed)
        .await;
    let failed = fixture.team.job(&job).unwrap();
    assert_eq!(failed.note_kind, Some(TeamNoteKind::FilesSetAside));
    let note = failed.note.unwrap_or_default();
    assert!(note.contains(&left.display().to_string()), "{note}");
    assert!(
        tokio::time::timeout(Duration::from_millis(300), fixture.claudes.recv())
            .await
            .is_err(),
        "the helper never ran in a worktree without its files"
    );
    assert!(left.join("src/a.rs").exists(), "nothing is lost");

    // Linux answers again: the person's retry puts them back, then the task runs.
    *fixture.linux.is_put_back_refused.lock().unwrap() = false;
    fixture.team.retry(&job).await.unwrap();
    let _claude = fixture.claudes.recv().await.unwrap();
    assert_eq!(names(&worktree), [".git", "src"]);
}

#[tokio::test]
async fn nothing_runs_or_goes_on_while_a_task_is_cleaned_up() {
    let mut fixture = fixture().await;
    let (job, _worktree) = fixture.reported().await;
    fixture.team.board().get_mut(&job).unwrap().is_cleaning = true;

    let replied = refusal(fixture.team.reply(&job, "more".into()).await.unwrap_err());
    assert_eq!(replied, CLEANING);
    let sent_back = fixture
        .team
        .send_back(&job, "fix it".into(), TeamSpeaker::Leader)
        .await
        .unwrap_err();
    assert_eq!(refusal(sent_back), CLEANING);
    let cleaned = refusal(fixture.team.clean(&job, false, true).await.unwrap_err());
    assert!(cleaned.contains("being cleaned up already"), "{cleaned}");
    fixture.team.board().get_mut(&job).unwrap().job.state = TeamJobState::Failed;
    let retried = refusal(fixture.team.retry(&job).await.unwrap_err());
    assert_eq!(retried, CLEANING);
    // One that waits for its worker is not started meanwhile.
    fixture.team.board().get_mut(&job).unwrap().job.state = TeamJobState::Queued;
    fixture.team.schedule().await;
    assert!(
        tokio::time::timeout(Duration::from_millis(300), fixture.claudes.recv())
            .await
            .is_err()
    );
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Queued);
}
