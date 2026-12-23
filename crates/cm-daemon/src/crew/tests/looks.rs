//! How often a task's work has git look through every file of its worktree, with git itself.
//! `--nocapture` shows every command of each step.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use cm_proto::{CrewTaskDiffQuery, CrewTaskState};
use serde_json::json;

use super::play::Played;
use super::{Fixture, fixture};
use crate::crew::engine::End;

fn git(cwd: &Path, args: &[&str]) {
    let output = cm_platform::std_child_output(
        Command::new("git")
            .args([
                "-c",
                "user.name=Tester",
                "-c",
                "user.email=tester@example.invalid",
            ])
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null"),
    )
    .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

/// The command without what never matters of it, and whether it looks through every file of a
/// worktree.
fn named(argv: &[String]) -> (String, bool) {
    let mut args = argv.iter().map(String::as_str).skip(1).peekable();
    while let Some(arg) = args.peek() {
        match *arg {
            "-c" => {
                args.next();
                args.next();
            }
            arg if arg.starts_with("--") => {
                args.next();
            }
            _ => break,
        }
    }
    let rest: Vec<&str> = args.collect();
    let has = |what: &str| rest.contains(&what);
    let Some(command) = rest.first() else {
        return (argv.join(" "), false);
    };
    if argv.first().map(String::as_str) != Some("git") {
        return (format!("({})", argv[0]), false);
    }
    match *command {
        "status" => ("status --porcelain".into(), true),
        "ls-files" if has("--unmerged") => ("ls-files --unmerged".into(), false),
        "ls-files" => (rest.join(" "), true),
        "diff" => {
            let commits = rest
                .iter()
                .take_while(|arg| **arg != "--")
                .filter(|arg| arg.len() == 40 && arg.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .count();
            let is_ranged = rest.iter().any(|arg| arg.contains("..")) || commits > 1;
            let is_limited = rest.last() != Some(&"--");
            let kind = [
                "--name-status",
                "--numstat",
                "--name-only",
                "--cached",
                "--no-index",
            ]
            .into_iter()
            .find(|kind| has(kind))
            .unwrap_or("(one file)");
            let is_scan = !is_ranged && !is_limited && !has("--cached") && !has("--no-index");
            (format!("diff {kind}"), is_scan)
        }
        command => (command.to_owned(), false),
    }
}

struct Real {
    fixture: Fixture,
    from: usize,
    /// The steps that took more than they may.
    over: Vec<String>,
}

impl Real {
    async fn new() -> Self {
        let mut fixture = fixture().await;
        git(&fixture.repo, &["init", "-q", "-b", "main"]);
        for at in 0..20 {
            std::fs::write(fixture.repo.join(format!("f{at}.txt")), "one\n").unwrap();
        }
        git(&fixture.repo, &["add", "--all"]);
        git(&fixture.repo, &["commit", "-qm", "start"]);
        fixture.use_git().await;
        Self {
            fixture,
            from: 0,
            over: Vec::new(),
        }
    }

    /// Once nothing of the crew's runs git any more.
    async fn quiet(&self) {
        let linux = &self.fixture.linux;
        let mut seen = linux.argvs().len();
        let mut same = 0;
        while same < 12 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let now = linux.argvs().len();
            let is_quiet = now == seen && !linux.is_running();
            same = if is_quiet { same + 1 } else { 0 };
            seen = now;
        }
    }

    /// What ran since the last time: git may have looked through a worktree `looks` times at
    /// most, and `others` programs may have run besides.
    async fn took(&mut self, what: &str, looks: usize, others: usize) {
        self.quiet().await;
        let argvs = self.fixture.linux.argvs();
        let mut counts: BTreeMap<(bool, String), usize> = BTreeMap::new();
        for argv in &argvs[self.from..] {
            let (name, is_look) = named(argv);
            *counts.entry((is_look, name)).or_default() += 1;
        }
        self.from = argvs.len();
        eprintln!("{what}:");
        for ((is_look, name), count) in &counts {
            let mark = if *is_look { "*" } else { " " };
            eprintln!("  {mark} {count} {name}");
        }
        for (is_look, most) in [(true, looks), (false, others)] {
            let of_kind = counts.iter().filter(|((found, _), _)| *found == is_look);
            let ran: usize = of_kind.map(|(_, count)| count).sum();
            if ran > most {
                let kind = if is_look { "looks" } else { "others" };
                self.over.push(format!("{what}: {ran} {kind}, not {most}"));
            }
        }
    }
}

/// Until what git found in a worktree counts for later.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

/// It reads the next message for it.
async fn reads(run: &mut Played) {
    let (id, ..) = run.message().await;
    run.delivered(&id).await;
}

fn change(run: &Played, file: &str, text: &str) {
    std::fs::write(run.spec.worktree.join(file), text).unwrap();
}

impl Real {
    async fn working(&self, member: &str, session: &str) -> (String, Played) {
        let task = self.fixture.start(member).await;
        let run = self.fixture.engines.next().await;
        assert_eq!(run.spec.task, task);
        run.started(session).await;
        (task, run)
    }

    /// As if the last look at the tasks' files for the board was longer ago.
    fn forget(&self, tasks: &[&String]) {
        let mut state = self.fixture.crew.state();
        for task in tasks {
            state.board.forget_task(task);
        }
    }

    async fn reported(&self, task: &str, run: &Played) {
        let done = json!({"outcome": "succeeded", "summary": "Done."});
        self.fixture.member(task, "report", done).await.unwrap();
        run.turn_ended("Done.").await;
        self.fixture.until(task, CrewTaskState::Done).await;
    }

    async fn merged(&self, task: &str) {
        let merged = self.fixture.lead("merge", json!({"tasks": [task]})).await;
        let merged = merged.unwrap();
        assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    }
}

#[tokio::test]
async fn git_looks_through_a_worktree_once_for_each_change_and_never_without_one() {
    let mut real = Real::new().await;
    let (first, mut run) = real.working("Codex", "s-1").await;
    let (second, second_run) = real.working("Codex", "s-2").await;
    let (third, third_run) = real.working("Front", "s-3").await;
    change(&second_run, "f8.txt", "second\n");
    change(&third_run, "f9.txt", "third\n");
    real.took("three tasks start", 3, 60).await;

    change(&run, "f1.txt", "changed\n");
    git(&run.spec.worktree, &["commit", "-qam", "one"]);
    settle().await;
    run.turn_ended("Still at it.").await;
    reads(&mut run).await;
    real.took("a turn that committed", 2, 12).await;

    change(&run, "f2.txt", "changed too\n");
    settle().await;
    run.turn_ended("What next?\nCM-ASK: go on?").await;
    real.fixture.until(&first, CrewTaskState::Asking).await;
    real.took("a turn that changed a file and asks", 1, 0).await;
    let answer = json!({"task": first, "answer": "yes"});
    real.fixture.lead("answer", answer).await.unwrap();
    reads(&mut run).await;
    real.took("it is answered", 0, 0).await;

    run.turn_ended("Nothing new.\nCM-ASK: and now?").await;
    real.fixture.until(&first, CrewTaskState::Asking).await;
    real.took("a turn that changed nothing and asks", 0, 0)
        .await;
    let answer = json!({"task": first, "answer": "yes"});
    real.fixture.lead("answer", answer).await.unwrap();
    reads(&mut run).await;
    let more = json!({"task": first, "text": "And then?"});
    real.fixture.lead("send", more).await.unwrap();
    run.turn_ended("Nothing new.").await;
    reads(&mut run).await;
    real.took("a turn that changed nothing and goes on", 1, 1)
        .await;

    real.reported(&second, &second_run).await;
    real.took("another task's turn that reported", 1, 6).await;
    second_run.end(End::Stopped);
    real.took("its run ends, with a file not committed", 4, 20)
        .await;
    settle().await;
    real.forget(&[&first, &second, &third]);
    real.merged(&second).await;
    real.took("it is merged, two other tasks open", 5, 45).await;

    change(&run, "new.txt", "new\n");
    settle().await;
    real.forget(&[&first, &second, &third]);
    real.reported(&first, &run).await;
    real.took("a turn that reported, the goal's branch moved", 1, 6)
        .await;
    run.end(End::Stopped);
    real.took("its run ends, with files not committed", 4, 20)
        .await;

    settle().await;
    let diff = |path: Option<&str>| CrewTaskDiffQuery {
        task: first.clone(),
        path: path.map(str::to_owned),
    };
    real.fixture.crew.task_diff(&diff(None)).await.unwrap();
    real.took("the Changes view opens", 3, 2).await;
    for file in ["f1.txt", "f2.txt"] {
        let of_one = diff(Some(file));
        real.fixture.crew.task_diff(&of_one).await.unwrap();
    }
    real.took("two files of it", 0, 4).await;

    for _ in 0..6 {
        let (goal, project) = (&real.fixture.goal, &real.fixture.project);
        real.fixture.crew.flow(goal).await.unwrap();
        real.fixture.crew.machines(project).await.unwrap();
        real.fixture.crew.inbox(project).await.unwrap();
        real.fixture.crew.task_detail(&first).await.unwrap();
    }
    real.took("its page open for a minute", 1, 0).await;

    real.forget(&[&first, &third]);
    let question =
        json!({"op": "post", "kind": "question", "text": "Who has it?", "paths": ["f1.txt"]});
    let posted = real.fixture.member(&third, "board", question).await;
    posted.unwrap();
    real.took(
        "a question for whoever changed a file, two tasks open",
        0,
        0,
    )
    .await;

    real.forget(&[&first, &third]);
    real.merged(&first).await;
    real.took("merged, another task open", 4, 40).await;
    drop(third_run);
    assert_eq!(real.over, Vec::<String>::new());
}
