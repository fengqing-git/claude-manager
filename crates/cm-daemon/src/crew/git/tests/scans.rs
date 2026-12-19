//! How often git looks through every file of a worktree: in a merge, once to commit what was
//! left and once more after the files are set aside; a spare, only once something in it changed.

use pretty_assertions::assert_eq;

use super::*;
use crate::crew::git::{Trees, managed};

impl Fixture {
    /// The git commands run since `from` that look through every file: `status`, and the
    /// comparisons (`diff --numstat`).
    fn scans(&self, from: usize) -> (usize, usize) {
        let argvs = self.linux.argvs();
        let count = |what: &str| {
            argvs[from..]
                .iter()
                .filter(|argv| argv.iter().any(|arg| arg == what))
                .count()
        };
        (count("status"), count("--numstat"))
    }

    fn ran(&self) -> usize {
        self.linux.argvs().len()
    }

    async fn keep_spares(&self, want: u32) -> Result<u32, String> {
        self.repos.spares(self.goal.clone(), want).await
    }
}

#[tokio::test]
async fn a_merge_looks_through_the_tasks_files_to_commit_them_and_once_they_are_set_aside() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    commit(&placed.worktree, "b.txt", "two\n");
    write(&placed.worktree, "left.txt", "not committed\n");
    let from = fixture.ran();
    let merged = fixture.merge("taaaaa", &placed).await.unwrap();
    assert!(matches!(merged, Merged::Done { .. }), "{merged:?}");
    assert!(!placed.worktree.exists());
    assert_eq!(fixture.scans(from), (2, 0));

    // Only a file shown as modified alone is compared, for its line endings.
    let placed = fixture.place("tbbbbb").await;
    write(&placed.worktree, "a.txt", "changed\n");
    let from = fixture.ran();
    let merged = fixture.merge("tbbbbb", &placed).await.unwrap();
    assert!(matches!(merged, Merged::Done { .. }), "{merged:?}");
    assert_eq!(fixture.scans(from), (2, 1));
    let goal = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    assert_eq!(
        std::fs::read_to_string(goal.join("a.txt")).unwrap(),
        "changed\n"
    );
}

#[tokio::test]
async fn a_spare_is_looked_through_again_only_once_something_in_it_changed() {
    let mut fixture = fixture();
    fixture.place("taaaaa").await;
    assert_eq!(fixture.keep_spares(1).await, Ok(1));
    let from = fixture.ran();
    assert_eq!(fixture.keep_spares(1).await, Ok(1));
    assert_eq!(fixture.scans(from), (1, 0), "a new spare");
    let from = fixture.ran();
    assert_eq!(fixture.keep_spares(1).await, Ok(1));
    assert_eq!(fixture.scans(from), (0, 0), "nothing changed");

    let spares: Vec<PathBuf> = managed(&fixture.repo)
        .into_iter()
        .filter(|each| each.is_spare)
        .map(|each| each.path)
        .collect();
    let [used] = <[PathBuf; 1]>::try_from(spares).unwrap();
    write(&used, "mine.txt", "x\n");
    let from = fixture.ran();
    assert_eq!(fixture.keep_spares(1).await, Ok(1), "another one is made");
    assert_eq!(fixture.scans(from), (1, 0), "used");
    let from = fixture.ran();
    assert_eq!(fixture.keep_spares(1).await, Ok(1));
    assert_eq!(fixture.scans(from), (1, 0), "only the new one");
    let from = fixture.ran();
    assert_eq!(fixture.keep_spares(1).await, Ok(1));
    assert_eq!(fixture.scans(from), (0, 0));

    // What git's index holds counts too.
    git(&used, &["add", "mine.txt"]);
    let from = fixture.ran();
    assert_eq!(fixture.keep_spares(1).await, Ok(1));
    assert_eq!(fixture.scans(from), (1, 0));
    assert!(used.join("mine.txt").exists(), "used, and left alone");
}
