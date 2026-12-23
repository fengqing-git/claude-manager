//! Questions that have git look through every file of a worktree: asked together it looks once,
//! while nothing changed it does not look again, and a few worktrees at most are looked through
//! at once, first those someone waits for.

use std::time::Duration;

use cm_proto::TeamChangedFile;
use pretty_assertions::assert_eq;

use super::*;
use crate::crew::git::{Compare, Trees, Urgency};

/// The comparison with where a task started, of all the files in its worktree.
fn is_look(argv: &[String]) -> bool {
    argv.iter().any(|arg| arg == "--numstat")
}

impl Fixture {
    /// The tasks whose worktrees were looked through, in order.
    fn looked(&self) -> Vec<String> {
        self.linux
            .folders_of(is_look)
            .iter()
            .filter_map(|folder| folder.to_str()?.rsplit('-').next())
            .map(str::to_owned)
            .collect()
    }

    async fn files(&self, id: &str, placed: &Placed, urgency: Urgency) -> Vec<TeamChangedFile> {
        self.repos
            .files(self.goal.clone(), task(id, Some(placed)), urgency)
            .await
            .unwrap()
    }

    /// Repositories that remember nothing.
    fn repos_anew(&self) -> LinuxRepos {
        repos(self.repo.parent().unwrap(), &self.store, &self.linux)
    }

    /// All that is said of the files of the task's worktree.
    async fn said(&self, repos: &LinuxRepos, placed: &Placed) -> String {
        let about = || (self.goal.clone(), task("taaaaa", Some(placed)));
        let (goal, of) = about();
        let files = repos.files(goal, of, Urgency::Waited).await.unwrap();
        let (goal, of) = about();
        let changes = repos.changes(goal, of).await.unwrap();
        let (goal, of) = about();
        let mark = repos.mark(goal, of).await.unwrap();
        let (goal, of) = about();
        let diff = repos.diff(goal, of, Compare::Open, None).await.unwrap();
        format!("{files:#?}\n{changes:#?}\n{mark:?}\n{diff:#?}")
    }
}

async fn until(what: &str, is_so: impl Fn() -> bool) {
    for _ in 0..1500 {
        if is_so() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("never: {what}");
}

/// Until a look at the files counts for later.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

#[tokio::test]
async fn questions_about_one_worktree_at_once_are_answered_by_one_look() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    write(&placed.worktree, "a.txt", "changed\n");
    settle().await;
    let gate = fixture.linux.hold(is_look);
    let asked = futures::future::join_all(
        [Urgency::Waited, Urgency::Background, Urgency::Waited]
            .map(|urgency| fixture.files("taaaaa", &placed, urgency)),
    );
    let release = async {
        until("the others wait", || fixture.repos.looks.waiting() == 2).await;
        assert_eq!(fixture.looked(), ["taaaaa"], "none begins beside the first");
        gate.close();
    };
    let (answers, ()) = tokio::join!(asked, release);
    assert_eq!(answers[0].len(), 1);
    assert_eq!(answers[0], answers[1]);
    assert_eq!(answers[0], answers[2]);
    assert_eq!(fixture.looked(), ["taaaaa"]);
}

#[tokio::test]
async fn what_changes_while_git_looks_is_seen_by_whoever_asks_then() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    settle().await;
    let gate = fixture.linux.hold(is_look);
    let first = fixture.files("taaaaa", &placed, Urgency::Waited);
    let second = async {
        until("git looks", || fixture.looked().len() == 1).await;
        write(&placed.worktree, "a.txt", "changed\n");
        fixture.files("taaaaa", &placed, Urgency::Waited).await
    };
    let release = async {
        until("another waits", || fixture.repos.looks.waiting() == 1).await;
        gate.close();
    };
    let (_, second, ()) = tokio::join!(first, second, release);
    assert_eq!(second.len(), 1, "{second:?}");
    assert_eq!(fixture.looked().len(), 2, "the first began before");
}

#[tokio::test]
async fn two_worktrees_are_looked_through_at_once_and_those_someone_waits_for_go_first() {
    let mut fixture = fixture();
    let mut placed = Vec::new();
    for id in ["taaaaa", "tbbbbb", "tccccc", "tddddd"] {
        placed.push((id, fixture.place(id).await));
    }
    let gate = fixture.linux.hold(is_look);
    let ask = |at: usize, urgency| {
        let (id, placed) = &placed[at];
        fixture.files(id, placed, urgency)
    };
    let waiting = |count: usize| {
        let looks = &fixture.repos.looks;
        until("one more waits", move || looks.waiting() == count)
    };
    let looked = |count: usize| {
        let fixture = &fixture;
        until("one more is looked through", move || {
            fixture.looked().len() == count
        })
    };
    let second = async {
        looked(1).await;
        ask(1, Urgency::Background).await
    };
    let third = async {
        waiting(1).await;
        ask(2, Urgency::Waited).await
    };
    let fourth = async {
        looked(2).await;
        ask(3, Urgency::Waited).await
    };
    let release = async {
        waiting(2).await;
        assert_eq!(
            fixture.looked(),
            ["taaaaa", "tccccc"],
            "two, one in the background"
        );
        gate.add_permits(1);
        looked(3).await;
        assert_eq!(fixture.repos.looks.waiting(), 1);
        gate.close();
    };
    tokio::join!(ask(0, Urgency::Background), second, third, fourth, release);
    assert_eq!(
        fixture.looked(),
        ["taaaaa", "tccccc", "tddddd", "tbbbbb"],
        "the one nobody waits for came second and goes last"
    );
}

/// What is left uncommitted is never known from before, and waits like any other look.
#[tokio::test]
async fn before_a_worktree_is_committed_git_looks_again_in_its_turn() {
    let is_status = |argv: &[String]| argv.iter().any(|arg| arg == "status");
    let mut fixture = fixture();
    let mut placed = Vec::new();
    for id in ["taaaaa", "tbbbbb", "tccccc"] {
        placed.push((id, fixture.place(id).await));
    }
    let (id, last) = &placed[2];
    write(&last.worktree, "a.txt", "changed\n");
    settle().await;
    fixture.files(id, last, Urgency::Waited).await;
    let from = fixture.linux.folders_of(is_status).len();
    let gate = fixture.linux.hold(is_look);
    let looks = placed[..2]
        .iter()
        .map(|(id, placed)| fixture.files(id, placed, Urgency::Waited));
    let commit = async {
        until("two are looked through", || fixture.looked().len() == 3).await;
        let still: Still = Arc::new(|| true);
        let goal = fixture.goal.clone();
        fixture
            .repos
            .commit(goal, task(id, Some(last)), still)
            .await
            .unwrap()
    };
    let release = async {
        until("it waits", || fixture.repos.looks.waiting() == 1).await;
        assert_eq!(fixture.linux.folders_of(is_status).len(), from);
        gate.close();
    };
    tokio::join!(futures::future::join_all(looks), commit, release);
    assert!(fixture.linux.folders_of(is_status).len() > from);
    assert_eq!(git(&last.worktree, &["status", "--porcelain"]), "");
}

#[tokio::test]
async fn while_nothing_changed_git_does_not_look_again() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    write(&placed.worktree, "a.txt", "changed\n");
    write(&placed.worktree, "new.txt", "new\n");
    settle().await;
    let first = fixture.said(&fixture.repos, &placed).await;
    let ran = fixture.linux.argvs().len();
    let about = || (fixture.goal.clone(), task("taaaaa", Some(&placed)));
    fixture.files("taaaaa", &placed, Urgency::Waited).await;
    let (goal, of) = about();
    fixture.repos.changes(goal, of).await.unwrap();
    let (goal, of) = about();
    fixture.repos.mark(goal, of).await.unwrap();
    let again = fixture.linux.argvs().split_off(ran);
    assert!(
        again.is_empty(),
        "nor for which commits it compares: {again:#?}"
    );
    assert_eq!(fixture.said(&fixture.repos, &placed).await, first);
    let again = fixture.linux.argvs().split_off(ran);
    let looks = again.iter().filter(|argv| {
        [
            "--numstat",
            "--name-status",
            "ls-files",
            "hash-object",
            "status",
        ]
        .iter()
        .any(|look| argv.iter().any(|arg| arg == look))
    });
    assert_eq!(looks.count(), 0, "{again:#?}");
}

/// Going through it came to nothing, and is not tried each time before git looks.
#[tokio::test]
async fn a_worktree_with_a_repository_in_it_is_left_to_git_for_a_while() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let vendor = placed.worktree.join("vendor");
    std::fs::create_dir(&vendor).unwrap();
    git(&vendor, &["init", "-q"]);
    settle().await;
    fixture.files("taaaaa", &placed, Urgency::Waited).await;
    std::fs::remove_dir_all(&vendor).unwrap();
    write(&placed.worktree, "a.txt", "changed\n");
    settle().await;
    for _ in 0..2 {
        let files = fixture.files("taaaaa", &placed, Urgency::Waited).await;
        assert_eq!(files.len(), 1, "{files:?}");
    }
    assert_eq!(fixture.looked().len(), 3, "it was not gone through again");
}

#[tokio::test]
async fn whatever_changes_is_answered_as_git_finds_it_then() {
    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let at = placed.worktree.clone();
    write(&at, "b.txt", "b\n");
    write(&at, "a.txt", "one more\n");
    let same_size_and_time = || {
        let file = at.join("a.txt");
        let before = std::fs::metadata(&file).unwrap().modified().unwrap();
        write(&at, "a.txt", "two more\n");
        let file = std::fs::File::options().append(true).open(file).unwrap();
        file.set_modified(before).unwrap();
    };
    let goal_moves = || {
        let goal = fixture.repo.join(".claude/worktrees/cm-goal-oaaaaa");
        commit(&goal, "goal.txt", "merged\n");
    };
    let changes: [(&str, &dyn Fn()); 12] = [
        (
            "words of the same length, the time set back",
            &same_size_and_time,
        ),
        ("a new file", &|| write(&at, "new.txt", "new\n")),
        ("more in it", &|| write(&at, "new.txt", "new\nand more\n")),
        ("a file left out", &|| write(&at, ".gitignore", "new.txt\n")),
        ("a file gone", &|| {
            std::fs::remove_file(at.join("b.txt")).unwrap()
        }),
        ("a file staged", &|| {
            git(&at, &["add", "a.txt"]);
        }),
        ("a commit", &|| {
            git(&at, &["commit", "-qam", "work"]);
        }),
        ("a commit taken back", &|| {
            git(&at, &["reset", "-q", "--soft", "HEAD~1"]);
        }),
        ("the goal's branch", &goal_moves),
        ("the goal's work taken in", &|| {
            git(&at, &["commit", "-qam", "work again"]);
            git(&at, &["merge", "-q", "--no-edit", "cm/goal/oaaaaa"]);
        }),
        ("what the repository leaves out", &|| {
            let exclude = fixture.repo.join(".git/info/exclude");
            let kept = std::fs::read_to_string(&exclude).unwrap();
            std::fs::write(exclude, format!("{kept}.gitignore\n")).unwrap();
        }),
        ("what git compares by", &|| {
            git(&fixture.repo, &["config", "core.fileMode", "false"]);
        }),
    ];
    for (what, change) in changes {
        settle().await;
        fixture.said(&fixture.repos, &placed).await;
        change();
        let anew = fixture.repos_anew();
        assert_eq!(
            fixture.said(&fixture.repos, &placed).await,
            fixture.said(&anew, &placed).await,
            "{what}"
        );
    }
}

/// Settings count by what they say, which would not tell that others were there for a while.
#[tokio::test]
async fn settings_changed_back_after_git_looked_do_not_bring_its_answer_back() {
    use std::os::unix::fs::PermissionsExt;

    let mut fixture = fixture();
    let placed = fixture.place("taaaaa").await;
    let script = placed.worktree.join("a.txt");
    std::fs::set_permissions(script, std::fs::Permissions::from_mode(0o755)).unwrap();
    git(&fixture.repo, &["config", "core.fileMode", "true"]);
    let config = fixture.repo.join(".git/config");
    let settings = std::fs::read(&config).unwrap();
    settle().await;
    let gate = fixture.linux.hold(is_look);
    let first = fixture.files("taaaaa", &placed, Urgency::Waited);
    let change = async {
        until("git looks", || fixture.looked().len() == 1).await;
        git(&fixture.repo, &["config", "core.fileMode", "false"]);
        gate.close();
    };
    let (first, ()) = tokio::join!(first, change);
    assert!(first.is_empty(), "as the settings were then: {first:?}");
    std::fs::write(&config, settings).unwrap();
    settle().await;
    let again = fixture.files("taaaaa", &placed, Urgency::Waited).await;
    assert_eq!(again.len(), 1, "{again:?}");
}
