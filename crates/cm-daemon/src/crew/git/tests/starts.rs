//! Where a task starts as the work branch moves on, and what of it is its own work.

use pretty_assertions::assert_eq;

use super::*;
use crate::crew::git::{Compare, Trees, Urgency};

impl Fixture {
    async fn files_of(&self, task: TaskGit) -> Vec<String> {
        let goal = self.goal.clone();
        let files = self.repos.files(goal, task, Urgency::Waited).await.unwrap();
        files.into_iter().map(|file| file.path).collect()
    }

    async fn shown_of(&self, task: TaskGit) -> Vec<String> {
        let diffed = self
            .repos
            .diff(self.goal.clone(), task, Compare::Open, None)
            .await
            .unwrap();
        diffed.files.into_iter().map(|file| file.path).collect()
    }

    fn goal_worktree(&self) -> PathBuf {
        self.repo.join(".claude/worktrees/cm-goal-oaaaaa")
    }
}

#[tokio::test]
async fn a_task_starts_from_what_the_work_branch_has_now() {
    let mut fixture = fixture();
    // A goal with no work of its own moves on to the work branch.
    fixture.place("taaaaa").await;
    let newer = commit(&fixture.repo, "main1.txt", "newer\n");
    let second = fixture.place("tbbbbb").await;
    assert_eq!(fixture.goal_head(), newer);
    assert_eq!(second.base.as_deref(), Some(newer.as_str()));
    assert!(second.worktree.join("main1.txt").exists());

    // One with work of its own takes it in with a merge.
    commit(&second.worktree, "b.txt", "two\n");
    fixture.merge("tbbbbb", &second).await.unwrap();
    let newest = commit(&fixture.repo, "main2.txt", "newest\n");
    let third = fixture.place("tccccc").await;
    let head = fixture.goal_head();
    git(
        &fixture.repo,
        &["merge-base", "--is-ancestor", &newest, &head],
    );
    assert_eq!(third.base.as_deref(), Some(head.as_str()));
    assert!(third.worktree.join("main2.txt").exists() && third.worktree.join("b.txt").exists());
    assert_eq!(
        git(&fixture.goal_worktree(), &["status", "--porcelain"]),
        ""
    );
    let standing = fixture.repos.standing(fixture.goal.clone()).await;
    assert_eq!(standing.unwrap().unwrap().ahead, 3, "the merge counts too");

    // Only a first start takes it in, and not while a task works in the goal's worktree.
    commit(&fixture.repo, "main3.txt", "later\n");
    let again = fixture
        .repos
        .place(fixture.goal.clone(), task("tccccc", Some(&third)))
        .await
        .unwrap();
    assert_eq!(again.base, third.base);
    fixture.goal.is_worktree_used = true;
    let fourth = fixture.place("tddddd").await;
    assert_eq!(fixture.goal_head(), head);
    assert!(!fourth.worktree.join("main3.txt").exists());
    fixture.goal.is_worktree_used = false;
    let fifth = fixture.place("teeeee").await;
    assert!(fifth.worktree.join("main3.txt").exists());
    assert!(!fixture.repo.join("HOOK_RAN").exists());
}

#[tokio::test]
async fn a_task_starts_all_the_same_when_the_work_branch_cannot_come_in() {
    let mut fixture = fixture();
    let first = fixture.place("taaaaa").await;
    commit(&first.worktree, "a.txt", "the goal's\n");
    fixture.merge("taaaaa", &first).await.unwrap();
    commit(&fixture.repo, "a.txt", "the person's\n");
    let before = fixture.goal_head();
    let second = fixture.place("tbbbbb").await;
    assert_eq!(fixture.goal_head(), before, "in conflict, the goal's stays");
    assert_eq!(second.base.as_deref(), Some(before.as_str()));
    assert_eq!(git(&second.worktree, &["rev-parse", "HEAD"]), before);
    let text = std::fs::read_to_string(second.worktree.join("a.txt")).unwrap();
    assert_eq!(text, "the goal's\n");
    assert_eq!(
        git(&fixture.goal_worktree(), &["status", "--porcelain"]),
        ""
    );

    // Nor when git will not: a file left in the goal's worktree is in the way.
    let mut fixture = super::fixture();
    fixture.place("taaaaa").await;
    write(&fixture.goal_worktree(), "new.txt", "left there\n");
    commit(&fixture.repo, "new.txt", "the person's\n");
    let before = fixture.goal_head();
    let placed = fixture.place("tbbbbb").await;
    assert_eq!(fixture.goal_head(), before);
    assert_eq!(placed.base.as_deref(), Some(before.as_str()));
    let left = std::fs::read_to_string(fixture.goal_worktree().join("new.txt")).unwrap();
    assert_eq!(left, "left there\n");
}

#[tokio::test]
async fn a_task_moved_onto_the_work_branch_counts_only_its_own_work() {
    let mut fixture = fixture();
    let reset = fixture.place("taaaaa").await;
    let rebased = fixture.place("tbbbbb").await;
    let merging = fixture.place("tccccc").await;
    let idle = fixture.place("tddddd").await;
    commit(&rebased.worktree, "rebased.txt", "mine\n");
    commit(&merging.worktree, "merging.txt", "mine\n");
    // The goal's branch falls behind what the person goes on with.
    commit(&fixture.repo, "main1.txt", "newer\n");
    commit(&fixture.repo, "main2.txt", "newest\n");

    // Moved onto it before its work is committed, then committed.
    let of_reset = || task("taaaaa", Some(&reset));
    git(&reset.worktree, &["reset", "-q", "--hard", "main"]);
    write(&reset.worktree, "a.txt", "changed\n");
    assert_eq!(fixture.files_of(of_reset()).await, ["a.txt"]);
    commit(&reset.worktree, "own.txt", "own\n");
    assert_eq!(fixture.files_of(of_reset()).await, ["a.txt", "own.txt"]);
    assert_eq!(fixture.shown_of(of_reset()).await, ["a.txt", "own.txt"]);

    // Rebased onto it, or with it merged in.
    git(&rebased.worktree, &["rebase", "-q", "main"]);
    let of_rebased = || task("tbbbbb", Some(&rebased));
    assert_eq!(fixture.files_of(of_rebased()).await, ["rebased.txt"]);
    let changes = fixture
        .repos
        .changes(fixture.goal.clone(), of_rebased())
        .await
        .unwrap();
    assert_eq!((changes.files, changes.insertions), (1, 1));
    git(&merging.worktree, &["merge", "-q", "--no-edit", "main"]);
    let of_merging = || task("tccccc", Some(&merging));
    assert_eq!(fixture.files_of(of_merging()).await, ["merging.txt"]);
    assert_eq!(fixture.shown_of(of_merging()).await, ["merging.txt"]);

    // One left where it started counts from there.
    write(&idle.worktree, "a.txt", "changed\n");
    assert_eq!(
        fixture.files_of(task("tddddd", Some(&idle))).await,
        ["a.txt"]
    );
}

#[tokio::test]
async fn a_task_that_merged_the_work_branch_counts_only_its_own_work() {
    let mut fixture = fixture();
    fixture.goal.keeps_merged = true;
    let first = fixture.place("taaaaa").await;
    commit(&first.worktree, "goal.txt", "the goal's own\n");
    fixture.merge("taaaaa", &first).await.unwrap();
    let placed = fixture.place("tbbbbb").await;
    commit(&placed.worktree, "mine.txt", "mine\n");
    commit(&fixture.repo, "main.txt", "the person's\n");
    git(&placed.worktree, &["merge", "-q", "--no-edit", "main"]);
    // Where it started lacks main's file and main lacks the goal's: neither is its work.
    let of_task = || task("tbbbbb", Some(&placed));
    assert_eq!(fixture.files_of(of_task()).await, ["mine.txt"]);

    // Merged into the goal's branch, it still counts what it did.
    let merged = fixture.merge("tbbbbb", &placed).await.unwrap();
    assert!(matches!(merged, Merged::Done { .. }), "{merged:?}");
    let finished = TaskGit {
        is_finished: true,
        ..of_task()
    };
    assert_eq!(fixture.files_of(finished).await, ["mine.txt"]);
}
