//! Cleaning up in the background, folders removed by hand, and committing what a done task left.

use pretty_assertions::assert_eq;

use super::*;

fn yes() -> Still {
    Arc::new(|| true)
}

impl Fixture {
    async fn sweep(&self, id: &str, placed: &Placed, is_merged: bool) -> Result<Swept, String> {
        let task = task(id, Some(placed));
        self.repos
            .sweep(self.goal.clone(), Some((task, is_merged)), yes())
            .await
    }

    async fn stays(&self, id: &str, placed: &Placed, why: &str) {
        let said = match self.sweep(id, placed, false).await {
            Ok(Swept::Cleaned(cleaned)) => {
                assert!(!cleaned.is_gone, "{why}");
                cleaned.kept.unwrap()
            }
            Ok(Swept::NotNow) => panic!("{why}: not now"),
            Err(problem) => problem,
        };
        assert!(said.contains(why), "{why}: {said}");
        assert!(placed.worktree.exists(), "{why}");
        assert!(has_branch(&self.repo, placed.branch.as_deref().unwrap()));
    }
}

fn is_listed(repo: &Path, worktree: &Path) -> bool {
    git(repo, &["worktree", "list", "--porcelain"])
        .lines()
        .any(|line| line == format!("worktree {}", worktree.display()))
}

const GONE: Swept = Swept::Cleaned(Cleaned::GONE);

#[tokio::test]
async fn a_closed_tasks_worktree_goes_and_its_work_stays() {
    let mut fixture = fixture();
    // Closed without merging, with a commit and something uncommitted.
    let placed = fixture.place("taaaaa").await;
    commit(&placed.worktree, "b.txt", "two\n");
    write(&placed.worktree, "c.txt", "three\n");
    let Ok(Swept::Cleaned(cleaned)) = fixture.sweep("taaaaa", &placed, false).await else {
        panic!("it goes");
    };
    assert!(cleaned.is_gone && cleaned.kept.unwrap().contains("which stays"));
    assert!(!placed.worktree.exists() && !is_listed(&fixture.repo, &placed.worktree));
    let branch = placed.branch.as_deref().unwrap();
    for file in ["b.txt", "c.txt"] {
        git(
            &fixture.repo,
            &["cat-file", "-e", &format!("{branch}:{file}")],
        );
    }
    // Again, there is nothing to do.
    assert_eq!(fixture.sweep("taaaaa", &placed, false).await, Ok(GONE));

    // One whose branch the goal has loses the branch too, one that was not merged keeps it.
    let merged = fixture.place("tbbbbb").await;
    assert_eq!(fixture.sweep("tbbbbb", &merged, true).await, Ok(GONE));
    assert!(!has_branch(&fixture.repo, "cm/front-end-tbbbbb"));
    let unmerged = fixture.place("tccccc").await;
    commit(&unmerged.worktree, "d.txt", "four\n");
    let Ok(Swept::Cleaned(cleaned)) = fixture.sweep("tccccc", &unmerged, true).await else {
        panic!("it goes");
    };
    assert!(cleaned.is_gone && cleaned.kept.unwrap().contains("not merged"));
    assert!(has_branch(&fixture.repo, "cm/front-end-tccccc"));
    assert!(!fixture.repo.join("HOOK_RAN").exists());
}

#[tokio::test]
async fn every_doubt_keeps_a_worktree() {
    let mut fixture = fixture();
    let secret = fixture.place("taaaaa").await;
    write(&secret.worktree, ".env", "A=1\n");
    fixture
        .stays("taaaaa", &secret, "look like secrets (.env)")
        .await;

    let nested = fixture.place("tbbbbb").await;
    let inner = nested.worktree.join("inner");
    std::fs::create_dir(&inner).unwrap();
    git(&inner, &["init", "-q"]);
    commit(&inner, "precious.txt", "x\n");
    fixture
        .stays("tbbbbb", &nested, "repositories of their own (inner/)")
        .await;
    assert!(inner.join("precious.txt").exists());

    // An ignored secret goes only when the project's folder has the same.
    let ignored = fixture.place("tccccc").await;
    write(
        &fixture.repo.join(".git/info"),
        "exclude",
        "/.claude/worktrees/\n.env\n",
    );
    write(&ignored.worktree, ".env", "A=1\n");
    fixture.stays("tccccc", &ignored, "only there (.env)").await;
    write(&fixture.repo, ".env", "A=1\n");
    assert_eq!(fixture.sweep("tccccc", &ignored, false).await, Ok(GONE));

    let elsewhere = fixture.place("tddddd").await;
    git(&elsewhere.worktree, &["checkout", "-q", "--detach"]);
    commit(&elsewhere.worktree, "e.txt", "x\n");
    fixture.stays("tddddd", &elsewhere, "on no branch").await;

    let locked = fixture.place("teeeee").await;
    let path = locked.worktree.to_str().unwrap();
    git(
        &fixture.repo,
        &["worktree", "lock", "--reason", "mine", path],
    );
    fixture.stays("teeeee", &locked, "locked").await;
}

#[tokio::test]
async fn only_what_the_store_recorded_for_the_task_is_touched() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    // The person's own, and another task's.
    let theirs = fixture.repo.join(".claude/worktrees/cm-mine-tzzzzz");
    let path = theirs.to_str().unwrap();
    git(
        &fixture.repo,
        &["worktree", "add", "-q", "-b", "mine", path],
    );
    let outside = fixture.repo.parent().unwrap().join("cm-front-end-taaaaa");
    for wrong in [&theirs, &outside] {
        let mut placed = placed.clone();
        placed.worktree.clone_from(wrong);
        let Ok(Swept::Cleaned(cleaned)) = fixture.sweep("taaaaa", &placed, true).await else {
            panic!("it is looked at");
        };
        assert!(!cleaned.is_gone);
    }
    assert!(theirs.join("a.txt").exists() && placed.worktree.join("a.txt").exists());
    // A folder that is no worktree of git's.
    git(
        &fixture.repo,
        &["worktree", "remove", placed.worktree.to_str().unwrap()],
    );
    std::fs::create_dir_all(&placed.worktree).unwrap();
    write(&placed.worktree, "precious.txt", "x\n");
    fixture
        .stays("taaaaa", &placed, "no worktree of git's")
        .await;
    // The task goes on meanwhile.
    let other = fixture.place("tbbbbb").await;
    let swept = fixture
        .repos
        .sweep(
            fixture.goal.clone(),
            Some((task("tbbbbb", Some(&other)), false)),
            Arc::new(|| false),
        )
        .await;
    assert_eq!(swept, Ok(Swept::NotNow));
    assert!(other.worktree.exists());
}

#[tokio::test]
async fn an_archived_goals_worktree_goes_only_when_it_is_clean() {
    let mut fixture = fixture();
    fixture.place("taaaaa").await;
    let goal = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    write(&goal, "half.txt", "x\n");
    let sweep =
        async |fixture: &Fixture| fixture.repos.sweep(fixture.goal.clone(), None, yes()).await;
    assert!(sweep(&fixture).await.unwrap_err().contains("not committed"));
    assert!(goal.join("half.txt").exists());
    std::fs::remove_file(goal.join("half.txt")).unwrap();
    assert_eq!(sweep(&fixture).await, Ok(GONE));
    assert!(!goal.exists() && has_branch(&fixture.repo, "cm/goal/oaaaaa"));
}

/// EN28J98B.
#[tokio::test]
async fn a_worktree_whose_folder_was_removed_by_hand_is_made_again() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let done = commit(&placed.worktree, "b.txt", "two\n");
    // The person's own, on a disk Linux does not see: it stays listed.
    let theirs = fixture.repo.parent().unwrap().join("theirs");
    let path = theirs.to_str().unwrap().to_owned();
    git(
        &fixture.repo,
        &["worktree", "add", "-q", "-b", "mine", &path],
    );
    std::fs::rename(&theirs, theirs.with_extension("away")).unwrap();
    std::fs::remove_dir_all(&placed.worktree).unwrap();
    let goal = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
    std::fs::remove_dir_all(&goal).unwrap();
    let place = async |fixture: &Fixture| {
        fixture
            .repos
            .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
            .await
    };
    let again = place(&fixture).await.unwrap();
    assert_eq!(git(&again.worktree, &["rev-parse", "HEAD"]), done);
    assert!(goal.join("a.txt").exists());
    assert!(is_listed(&fixture.repo, &theirs), "nothing else is pruned");

    // Its .git went, its files are there: it is left alone.
    std::fs::remove_file(again.worktree.join(".git")).unwrap();
    let refused = place(&fixture).await.unwrap_err();
    assert!(refused.contains("the folder is there"), "{refused}");
    assert!(again.worktree.join("b.txt").exists());
    std::fs::remove_dir_all(&again.worktree).unwrap();
    place(&fixture).await.unwrap();

    // Commits that only its HEAD had.
    git(&again.worktree, &["checkout", "-q", "--detach"]);
    let only = commit(&again.worktree, "c.txt", "three\n");
    std::fs::remove_dir_all(&again.worktree).unwrap();
    let refused = place(&fixture).await.unwrap_err();
    assert!(refused.contains(&only), "{refused}");
    git(&fixture.repo, &["branch", "kept", &only]);
    place(&fixture).await.unwrap();
}

/// A clean-up that was cut short had moved its files aside: they go back.
#[tokio::test]
async fn what_a_clean_up_set_aside_whole_is_not_a_folder_removed_by_hand() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    write(&placed.worktree, "half.txt", "x\n");
    let aside = placed
        .worktree
        .with_file_name(".cm-task-aside.cm-front-end-taaaaa.0a1b2c");
    std::fs::rename(&placed.worktree, &aside).unwrap();
    fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
        .await
        .unwrap();
    assert!(placed.worktree.join("half.txt").exists() && !aside.exists());
}

/// 62E8RQXZ-6.
#[tokio::test]
async fn a_done_tasks_branch_is_what_it_reported() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    write(&placed.worktree, "work.txt", "x\n");
    write(&placed.worktree, ".env", "A=1\n");
    let commit = async |fixture: &Fixture, still: Still| {
        fixture
            .repos
            .commit(fixture.goal.clone(), task("taaaaa", Some(&placed)), still)
            .await
            .unwrap()
    };
    let nothing = commit(&fixture, Arc::new(|| false)).await;
    assert!(!nothing.is_committed, "it goes on");
    let committed = commit(&fixture, yes()).await;
    assert!(committed.is_committed && committed.left_out.unwrap().contains(".env"));
    let branch = placed.branch.as_deref().unwrap();
    let files = git(&fixture.repo, &["ls-tree", "--name-only", branch]);
    assert!(
        files.contains("work.txt") && !files.contains(".env"),
        "{files}"
    );
    assert!(placed.worktree.join(".env").exists());
    let author = git(&fixture.repo, &["log", "-1", "--format=%an", branch]);
    assert_eq!(author, "Front End (Claude Manager)");
}

/// What a clean-up that was cut short leaves: the files aside, nothing but `.git` in the worktree.
fn cut_short(placed: &Placed) -> PathBuf {
    let name = placed.worktree.file_name().unwrap().to_str().unwrap();
    let aside = placed
        .worktree
        .with_file_name(format!(".cm-task-aside.{name}.0a1b2c"));
    std::fs::create_dir(&aside).unwrap();
    for entry in std::fs::read_dir(&placed.worktree).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != ".git" {
            std::fs::rename(entry.path(), aside.join(entry.file_name())).unwrap();
        }
    }
    aside
}

fn tree(repo: &Path, branch: &str) -> String {
    git(repo, &["ls-tree", "-r", "--name-only", branch])
}

#[tokio::test]
async fn a_clean_up_cut_short_never_reads_as_everything_deleted() {
    // Merged, swept, placed again (a message reopened it) and committed as it reported.
    for what in ["merge", "sweep", "place", "commit"] {
        let mut fixture = fixture();
        let placed = fixture.place("taaaaa").await;
        commit(&placed.worktree, "b.txt", "two\n");
        write(&placed.worktree, "half.txt", "x\n");
        let aside = cut_short(&placed);
        let branch = placed.branch.as_deref().unwrap();
        let the_task = || task("taaaaa", Some(&placed));
        let goal = fixture.goal.clone();
        match what {
            "merge" => {
                let merged = fixture.merge("taaaaa", &placed).await.unwrap();
                assert!(matches!(merged, Merged::Done { .. }), "{merged:?}");
                let files = tree(&fixture.repo, "cm/goal/oaaaaa");
                assert_eq!(files, "a.txt\nb.txt\nhalf.txt");
            }
            "sweep" => {
                let swept = fixture.sweep("taaaaa", &placed, false).await.unwrap();
                assert!(matches!(swept, Swept::Cleaned(cleaned) if cleaned.is_gone));
                assert_eq!(tree(&fixture.repo, branch), "a.txt\nb.txt\nhalf.txt");
            }
            "place" => {
                fixture.repos.place(goal, the_task()).await.unwrap();
                let status = git(&placed.worktree, &["status", "--porcelain"]);
                assert_eq!(status, "?? half.txt");
            }
            _ => {
                fixture.repos.commit(goal, the_task(), yes()).await.unwrap();
                assert_eq!(tree(&fixture.repo, branch), "a.txt\nb.txt\nhalf.txt");
            }
        }
        assert!(!aside.exists(), "{what}");
    }
}

#[tokio::test]
async fn files_that_do_not_all_go_back_keep_the_worktree_from_everything() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let aside = cut_short(&placed);
    // Something took a name meanwhile.
    write(&placed.worktree, "a.txt", "new\n");
    let place = async |fixture: &Fixture| {
        let task = task("taaaaa", Some(&placed));
        fixture.repos.place(fixture.goal.clone(), task).await
    };
    for _ in 0..2 {
        let refused = place(&fixture).await.unwrap_err();
        assert!(refused.contains(".cm-task-kept."), "{refused}");
        assert!(fixture.merge("taaaaa", &placed).await.is_err());
        assert!(fixture.sweep("taaaaa", &placed, false).await.is_err());
    }
    assert!(!aside.exists() && placed.worktree.exists());
    let kept = std::fs::read_dir(placed.worktree.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap())
        .find(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".cm-task-kept.")
        })
        .unwrap();
    assert!(kept.path().join("a.txt").exists());
    std::fs::remove_dir_all(kept.path()).unwrap();
    place(&fixture).await.unwrap();
}

#[tokio::test]
async fn every_file_missing_is_never_committed_for_a_member() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    std::fs::remove_file(placed.worktree.join("a.txt")).unwrap();
    write(&placed.worktree, "log.txt", "x\n");
    let refused = fixture.merge("taaaaa", &placed).await.unwrap_err();
    assert!(refused.contains("every file"), "{refused}");
    // Its own commit says it is meant.
    git(&placed.worktree, &["add", "--all"]);
    git(&placed.worktree, &["commit", "-qm", "rewrite"]);
    assert!(matches!(
        fixture.merge("taaaaa", &placed).await.unwrap(),
        Merged::Done { .. }
    ));
}

/// What is left of a removed worktree is not given to the one made again at its place.
#[tokio::test]
async fn what_is_being_deleted_is_never_put_back() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let folder = placed.worktree.parent().unwrap().to_owned();
    let old = |prefix: &str| {
        let number = prefix.len();
        folder.join(format!("{prefix}cm-front-end-taaaaa.0a1b{number}"))
    };
    let gone = || {
        std::fs::read_dir(&folder)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().starts_with(".cm-task-")
            })
            .count()
    };
    for prefix in [".cm-task-gone.", ".cm-task-aside."] {
        // Git forgot it, and deleting what it was had only begun.
        git(
            &fixture.repo,
            &["worktree", "remove", placed.worktree.to_str().unwrap()],
        );
        std::fs::create_dir(old(prefix)).unwrap();
        write(&old(prefix), "stale.txt", "x\n");
        fixture
            .repos
            .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
            .await
            .unwrap();
        assert!(!placed.worktree.join("stale.txt").exists(), "{prefix}");
        assert!(!old(".cm-task-aside.").exists());
    }
    // The next clean-up deletes what is left.
    assert_eq!(fixture.sweep("taaaaa", &placed, true).await, Ok(GONE));
    for _ in 0..200 {
        if gone() == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(gone(), 0);
}

/// Past 64 KiB of names, a secret is still seen.
#[tokio::test]
async fn a_secret_after_many_new_files_is_not_committed() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    for number in 0..1500 {
        let name = format!("{number:04}-{}", "n".repeat(60));
        write(&placed.worktree, &name, "x\n");
    }
    write(&placed.worktree, "zz.pem", "x\n");
    let Merged::Done { cleaned, .. } = fixture.merge("taaaaa", &placed).await.unwrap() else {
        panic!("it merges");
    };
    assert!(cleaned.kept.unwrap().contains("zz.pem"));
    assert!(!tree(&fixture.repo, "cm/goal/oaaaaa").contains("zz.pem"));
    assert!(placed.worktree.join("zz.pem").exists());
}

#[tokio::test]
async fn ignored_repositories_and_worktrees_inside_keep_a_worktree() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    // Claude Code's own worktree of a subagent, hidden by the repository's exclude file.
    let inner = placed.worktree.join(".claude/worktrees/agent");
    let path = inner.to_str().unwrap().to_owned();
    git(
        &placed.worktree,
        &["worktree", "add", "-q", "-b", "agent", &path],
    );
    write(&inner, "work.txt", "x\n");
    assert_eq!(git(&placed.worktree, &["status", "--porcelain"]), "");
    fixture.stays("taaaaa", &placed, "another worktree").await;
    git(&fixture.repo, &["worktree", "remove", "--force", &path]);

    // An ignored clone: whole on its remote it goes, with work of its own it stays.
    write(
        &fixture.repo.join(".git/info"),
        "exclude",
        "/.claude/worktrees/\ndeps/\n",
    );
    let deps = placed.worktree.join("deps");
    std::fs::create_dir(&deps).unwrap();
    git(
        &deps,
        &["clone", "-q", fixture.repo.to_str().unwrap(), "lib"],
    );
    commit(&deps.join("lib"), "work.txt", "x\n");
    fixture
        .stays("taaaaa", &placed, "only there (deps/lib)")
        .await;
    git(&deps.join("lib"), &["checkout", "-q", "."]);
    std::fs::remove_dir_all(deps.join("lib")).unwrap();
    git(
        &deps,
        &["clone", "-q", fixture.repo.to_str().unwrap(), "lib"],
    );
    write(&deps.join("lib"), "half.txt", "x\n");
    fixture
        .stays("taaaaa", &placed, "only there (deps/lib)")
        .await;
    std::fs::remove_file(deps.join("lib/half.txt")).unwrap();
    assert_eq!(fixture.sweep("taaaaa", &placed, false).await, Ok(GONE));
}

#[tokio::test]
async fn making_a_worktree_runs_no_hook() {
    use std::os::unix::fs::PermissionsExt;

    let mut fixture = fixture();
    let hook = fixture.repo.join(".git/hooks/post-checkout");
    let ran = fixture.repo.join("CHECKED_OUT");
    let text = format!("#!/bin/sh\ntouch '{}'\n", ran.display());
    write(hook.parent().unwrap(), "post-checkout", &text);
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    let placed = fixture.place("taaaaa").await;
    fixture.sweep("taaaaa", &placed, false).await.unwrap();
    // From its branch, as well as with a new one.
    let again = task("taaaaa", Some(&placed));
    fixture
        .repos
        .place(fixture.goal.clone(), again)
        .await
        .unwrap();
    assert!(placed.worktree.exists() && !ran.exists());
}

#[tokio::test]
async fn nothing_follows_a_link_in_a_worktrees_place() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let away = fixture.repo.parent().unwrap().join("away");
    std::fs::create_dir_all(away.join(".cm-attachments")).unwrap();
    write(&away.join(".cm-attachments"), "theirs.png", "x");
    let moved = placed.worktree.with_extension("moved");
    std::fs::rename(&placed.worktree, &moved).unwrap();
    std::os::unix::fs::symlink(&away, &placed.worktree).unwrap();
    let place = fixture
        .repos
        .place(fixture.goal.clone(), task("taaaaa", Some(&placed)))
        .await;
    assert!(place.unwrap_err().contains("is a link"));
    assert!(
        fixture
            .merge("taaaaa", &placed)
            .await
            .unwrap_err()
            .contains("is a link")
    );
    assert!(fixture.sweep("taaaaa", &placed, false).await.is_err());
    assert!(away.join(".cm-attachments/theirs.png").exists());
}
