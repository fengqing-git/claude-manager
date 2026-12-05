//! A fork's branch, made with what the original committed.

use pretty_assertions::assert_eq;

use super::*;
use crate::crew::git::{Trees, managed};

impl Fixture {
    async fn work_of(&self, task: TaskGit) -> Option<String> {
        self.repos
            .work_to_fork(self.goal.clone(), task)
            .await
            .unwrap()
    }

    async fn place_fork(&self, id: &str, from: &str) -> Result<Placed, String> {
        let task = TaskGit {
            from: Some(from.to_owned()),
            ..task(id, None)
        };
        self.repos.place(self.goal.clone(), task).await
    }
}

fn pinned(from: &str) -> TaskGit {
    TaskGit {
        from: Some(from.to_owned()),
        ..task("tfffff", None)
    }
}

#[tokio::test]
async fn a_fork_starts_with_what_the_original_committed() {
    let mut fixture = fixture();
    let original = fixture.place("taaaaa").await;
    let of_original = || task("taaaaa", Some(&original));
    assert_eq!(fixture.work_of(task("tzzzzz", None)).await, None);
    assert_eq!(fixture.work_of(of_original()).await, None, "no commit yet");
    let tip = commit(&original.worktree, "b.txt", "two\n");
    write(&original.worktree, "loose.txt", "not committed\n");
    assert_eq!(fixture.work_of(of_original()).await, Some(tip.clone()));
    assert_eq!(fixture.work_of(pinned(&tip)).await, Some(tip.clone()));
    let left = fixture.goal_head();

    // The goal moves on before the fork starts.
    let other = fixture.place("tbbbbb").await;
    commit(&other.worktree, "c.txt", "three\n");
    fixture.merge("tbbbbb", &other).await.unwrap();

    // It takes a spare worktree like any first start.
    let spares = fixture.repos.spares(fixture.goal.clone(), 1).await;
    assert_eq!(spares, Ok(1));
    let fork = fixture.place_fork("tccccc", &tip).await.unwrap();
    assert!(managed(&fixture.repo).iter().all(|each| !each.is_spare));
    assert_eq!(fork.branch.as_deref(), Some("cm/front-end-tccccc"));
    assert_eq!(git(&fork.worktree, &["rev-parse", "HEAD"]), tip);
    assert_eq!(fork.base.as_deref(), Some(left.as_str()));
    assert!(fork.worktree.join("b.txt").exists());
    assert!(!fork.worktree.join("loose.txt").exists());
    assert!(original.worktree.join("loose.txt").exists());
    let of_fork = || task("tccccc", Some(&fork));
    let changes = fixture
        .repos
        .changes(fixture.goal.clone(), of_fork())
        .await
        .unwrap();
    assert_eq!(changes.files, 1);
    let again = fixture
        .repos
        .place(fixture.goal.clone(), of_fork())
        .await
        .unwrap();
    assert_eq!(again.base, fork.base);

    // Once the goal has that work, a fork of it starts at the goal's branch.
    let merged = fixture.merge("tccccc", &fork).await.unwrap();
    assert!(matches!(merged, Merged::Done { .. }), "{merged:?}");
    assert_eq!(fixture.work_of(pinned(&tip)).await, None);
    let late = fixture.place_fork("tddddd", &tip).await.unwrap();
    assert_eq!(late.base, Some(fixture.goal_head()));
    assert_eq!(
        git(&late.worktree, &["rev-parse", "HEAD"]),
        fixture.goal_head()
    );

    let missing = "1".repeat(40);
    let gone = fixture.place_fork("teeeee", &missing).await.unwrap_err();
    assert!(gone.contains("forked from is gone"), "{gone}");
    assert!(!has_branch(&fixture.repo, "cm/front-end-teeeee"));
    assert!(!fixture.repo.join("HOOK_RAN").exists());
}
