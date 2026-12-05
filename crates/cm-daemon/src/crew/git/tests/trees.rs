//! Handing in and taking in what a queue merged, comparing, removing by hand, and spares.

use cm_proto::CrewDiffStatus;
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::git::{Compare, Confirmed, Diffed, Ready, Removal, Trees, managed};

fn yes() -> Still {
    Arc::new(|| true)
}

impl Fixture {
    async fn ready(&self, id: &str, placed: &Placed) -> Ready {
        let task = task(id, Some(placed));
        self.repos.ready(self.goal.clone(), task).await.unwrap()
    }

    async fn confirm(&self, id: &str, placed: &Placed, commit: &str) -> Confirmed {
        let task = task(id, Some(placed));
        self.repos
            .confirm(self.goal.clone(), task, commit.to_owned())
            .await
            .unwrap()
    }

    async fn diff(&self, placed: &Placed, compare: Compare, path: &str) -> Diffed {
        let task = task("taaaaa", Some(placed));
        self.repos
            .diff(self.goal.clone(), task, compare, Some(path.to_owned()))
            .await
            .unwrap()
    }

    async fn remove(&self, removal: &Removal, still: Still) -> Result<Cleaned, String> {
        self.repos
            .remove(self.goal.clone(), removal.clone(), still)
            .await
    }

    async fn spares(&self, want: u32) -> Result<u32, String> {
        self.repos.spares(self.goal.clone(), want).await
    }

    fn spare_folders(&self) -> Vec<PathBuf> {
        managed(&self.repo)
            .into_iter()
            .filter(|each| each.is_spare)
            .map(|each| each.path)
            .collect()
    }
}

#[tokio::test]
async fn a_handed_in_branch_is_taken_once_the_work_branch_has_it() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let branch = placed.branch.clone().unwrap();
    write(&placed.worktree, "b.txt", "two\n");
    let ready = fixture.ready("taaaaa", &placed).await;
    let Ready::Branch { commit: handed } = ready.clone() else {
        panic!("{ready:?}");
    };
    assert_eq!(git(&fixture.repo, &["rev-parse", &branch]), handed);
    git(
        &fixture.repo,
        &["cat-file", "-e", &format!("{handed}:b.txt")],
    );

    let not_there = Confirmed::NotThere {
        into: "main".into(),
    };
    assert_eq!(fixture.confirm("taaaaa", &placed, &handed).await, not_there);
    assert_eq!(fixture.confirm("taaaaa", &placed, "main").await, not_there);
    assert!(placed.worktree.exists());
    // The queue merges it into the work branch.
    git(
        &fixture.repo,
        &["merge", "-q", "--no-ff", "-m", "queue", &handed],
    );
    let confirmed = fixture.confirm("taaaaa", &placed, &handed[..12]).await;
    assert_eq!(
        confirmed,
        Confirmed::Done {
            commit: handed.clone(),
            cleaned: Cleaned::GONE,
        }
    );
    git(
        &fixture.repo,
        &["merge-base", "--is-ancestor", &handed, "cm/goal/oaaaaa"],
    );
    assert!(!placed.worktree.exists() && !has_branch(&fixture.repo, &branch));

    // One the queue squashed: the commit it became is what counts.
    let squashed = fixture.place("tbbbbb").await;
    commit(&squashed.worktree, "c.txt", "three\n");
    let theirs = squashed.branch.clone().unwrap();
    git(&fixture.repo, &["merge", "-q", "--squash", &theirs]);
    git(&fixture.repo, &["commit", "-qm", "squashed"]);
    let became = git(&fixture.repo, &["rev-parse", "HEAD"]);
    let Confirmed::Done { cleaned, .. } = fixture.confirm("tbbbbb", &squashed, &became).await
    else {
        panic!("it is there");
    };
    assert!(cleaned.is_gone, "{cleaned:?}");
    assert!(!squashed.worktree.exists());

    let idle = fixture.place("tccccc").await;
    assert_eq!(fixture.ready("tccccc", &idle).await, Ready::Nothing);
    fixture
        .repos
        .exclude_reports(fixture.goal.clone())
        .await
        .unwrap();
    let excluded = std::fs::read_to_string(fixture.repo.join(".git/info/exclude")).unwrap();
    assert!(excluded.contains(".claude/crew-files"), "{excluded}");
    assert!(!fixture.repo.join("HOOK_RAN").exists());
}

fn shown(diffed: &Diffed) -> Vec<(&str, CrewDiffStatus)> {
    diffed
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.status))
        .collect()
}

#[tokio::test]
async fn the_changes_of_a_task_follow_how_it_stands() {
    use CrewDiffStatus::{Added, Modified};

    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    commit(&placed.worktree, "b.txt", "two\n");
    write(&placed.worktree, "a.txt", "one\nmore\n");
    std::fs::create_dir_all(placed.worktree.join("src")).unwrap();
    write(&placed.worktree, "src/new.txt", "fresh\n");
    std::fs::write(placed.worktree.join("pic.bin"), [0_u8, 1, 2, 0]).unwrap();

    let open = fixture.diff(&placed, Compare::Open, "a.txt").await;
    assert_eq!(
        shown(&open),
        [
            ("a.txt", Modified),
            ("b.txt", Added),
            ("pic.bin", Added),
            ("src/new.txt", Added)
        ]
    );
    assert_eq!(open.path.as_deref(), Some("a.txt"));
    assert_eq!(open.hunks[0].lines, [" one", "+more"]);
    assert!(open.head.is_none() && !open.is_binary && !open.is_cut);
    let new = fixture.diff(&placed, Compare::Open, "src/new.txt").await;
    assert_eq!(new.hunks[0].lines, ["+fresh"]);
    let binary = fixture.diff(&placed, Compare::Open, "pic.bin").await;
    assert!(binary.is_binary && binary.hunks.is_empty(), "{binary:?}");
    let other = fixture.diff(&placed, Compare::Open, "/etc/hosts").await;
    assert_eq!((other.path, other.hunks.len()), (None, 0));

    let Ready::Branch { commit: head } = fixture.ready("taaaaa", &placed).await else {
        panic!("there is work to hand in");
    };
    let upto = fixture
        .diff(&placed, Compare::Upto { head: head.clone() }, "b.txt")
        .await;
    assert_eq!(upto.head.as_deref(), Some(head.as_str()));
    assert_eq!(upto.hunks[0].lines, ["+two"]);

    let merged = fixture.merge("taaaaa", &placed).await.unwrap();
    let Merged::Done { commit, .. } = merged else {
        panic!("{merged:?}");
    };
    for compare in [Compare::Merge { commit }, Compare::Upto { head }] {
        let after = fixture.diff(&placed, compare.clone(), "a.txt").await;
        assert_eq!(after.files.len(), 4, "{compare:?}: {after:?}");
        assert_eq!(after.hunks[0].lines, [" one", "+more"], "{compare:?}");
    }
}

#[tokio::test]
async fn a_worktree_removed_by_hand_loses_no_work() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    write(&placed.worktree, "left.txt", "work\n");
    let removal = Removal::Task {
        task: task("taaaaa", Some(&placed)),
        path: placed.worktree.clone(),
        is_merged: false,
    };
    let kept = fixture.remove(&removal, Arc::new(|| false)).await.unwrap();
    assert!(!kept.is_gone && placed.worktree.exists(), "used again");
    let cleaned = fixture.remove(&removal, yes()).await.unwrap();
    assert!(cleaned.is_gone, "{cleaned:?}");
    assert!(!placed.worktree.exists());
    git(
        &fixture.repo,
        &["cat-file", "-e", "cm/front-end-taaaaa:left.txt"],
    );

    // One nothing knows goes only without anything uncommitted; its branch stays.
    let stray = fixture.repo.join(".claude/worktrees/cm-stray-x0001");
    let path = stray.to_str().unwrap().to_owned();
    git(
        &fixture.repo,
        &["worktree", "add", "-q", "-b", "mine", &path],
    );
    write(&stray, "b.txt", "x\n");
    let other = Removal::Other {
        path: stray.clone(),
    };
    let refused = fixture.remove(&other, yes()).await.unwrap_err();
    assert!(refused.contains("not committed"), "{refused}");
    git(&stray, &["add", "--all"]);
    git(&stray, &["commit", "-qm", "x"]);
    assert_eq!(fixture.remove(&other, yes()).await, Ok(Cleaned::GONE));
    assert!(!stray.exists() && has_branch(&fixture.repo, "mine"));

    let outside = Removal::Other {
        path: fixture.repo.clone(),
    };
    assert!(fixture.remove(&outside, yes()).await.is_err());
}

#[tokio::test]
async fn a_spare_is_made_ahead_and_the_next_task_takes_it() {
    let mut fixture = fixture();
    // The goal has its branch once a task was placed.
    fixture.place("taaaaa").await;
    assert_eq!(fixture.spares(1).await, Ok(1));
    assert_eq!(fixture.spares(1).await, Ok(1), "no more than asked");
    let [spare] = <[PathBuf; 1]>::try_from(fixture.spare_folders()).unwrap();
    assert!(spare.join("a.txt").exists());

    let placed = fixture.place("tbbbbb").await;
    assert!(!spare.exists(), "taken");
    assert!(placed.worktree.join("a.txt").exists());
    let branch = git(&placed.worktree, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(Some(branch), placed.branch);
    assert_eq!(git(&placed.worktree, &["status", "--porcelain"]), "");
    assert_eq!(
        git(&placed.worktree, &["rev-parse", "HEAD"]),
        fixture.goal_head()
    );
    let link = std::fs::read_to_string(placed.worktree.join(".git")).unwrap();
    assert!(
        link.starts_with("gitdir: ../../../.git/worktrees/"),
        "{link}"
    );

    // One someone used is left alone, and is not taken.
    assert_eq!(fixture.spares(1).await, Ok(1));
    let [used] = <[PathBuf; 1]>::try_from(fixture.spare_folders()).unwrap();
    write(&used, "mine.txt", "x\n");
    let next = fixture.place("tccccc").await;
    assert!(used.join("mine.txt").exists());
    assert!(!next.worktree.join("mine.txt").exists());
    assert_eq!(fixture.spares(0).await, Ok(0));
    assert_eq!(fixture.spare_folders(), vec![used.clone()]);

    std::fs::remove_file(used.join("mine.txt")).unwrap();
    assert_eq!(fixture.spares(0).await, Ok(0));
    assert_eq!(fixture.spare_folders(), Vec::<PathBuf>::new());
    assert!(!fixture.repo.join("HOOK_RAN").exists());
}
