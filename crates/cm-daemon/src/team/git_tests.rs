use super::*;

#[test]
fn counts_the_files_a_diff_changed() {
    let stat = " src/a.rs | 2 +-\n src/b.rs | 9 +++++++++\n 2 files changed, 10 insertions(+), 1 deletion(-)\n";
    assert_eq!(changed_files(stat), Some(2));
    assert_eq!(
        changed_files(" a | 1 +\n 1 file changed, 1 insertion(+)\n"),
        Some(1)
    );
    assert_eq!(changed_files(""), Some(0));
    assert_eq!(changed_files("garbage"), None);
}

#[test]
fn numstat_lists_each_file_with_its_lines() {
    let listed = files("3\t1\tsrc/a.rs\n-\t-\tlogo.png\nbad line\n");
    assert_eq!(
        listed,
        [
            TeamChangedFile {
                path: "src/a.rs".into(),
                added: Some(3),
                removed: Some(1),
            },
            TeamChangedFile {
                path: "logo.png".into(),
                added: None,
                removed: None,
            },
        ]
    );
    assert_eq!(files(&"1\t1\tf\n".repeat(600)).len(), MAX_FILES);
}

#[test]
fn keeps_output_within_its_limit() {
    let mut buffer = Vec::new();
    keep(&mut buffer, &vec![b'a'; MAX_OUTPUT - 1]);
    keep(&mut buffer, b"bcd");
    assert_eq!(buffer.len(), MAX_OUTPUT);
    assert_eq!(lines("x\n\n y \n", 5), ["x", "y"]);
    assert_eq!(lines(&"z\n".repeat(10), 3).len(), 3);
}

#[test]
fn a_command_is_named_without_its_settings() {
    assert_eq!(
        command_name(&["git", "-c", "checkout.workers=8", "worktree", "add", "x"]),
        "git worktree"
    );
    assert_eq!(command_name(&["git", "status"]), "git status");
    assert_eq!(command_name(&["sh", "-c", "true"]), "sh -c");
}

#[test]
fn failures_say_what_git_said_first() {
    let ran = Ran {
        stdout: String::new(),
        code: Some(128),
        stderr: "fatal: a branch named 'cm/x/t1' already exists\nmore\n".into(),
    };
    assert_eq!(
        failed("git worktree add", &ran),
        "git worktree add failed: fatal: a branch named 'cm/x/t1' already exists"
    );
    let quiet = Ran {
        stderr: String::new(),
        ..ran
    };
    assert_eq!(
        failed("git log", &quiet),
        "git log failed with exit code 128"
    );
}

#[test]
fn only_worktrees_claude_manager_made_are_relinked() {
    let repo = "/mnt/cm-host/c/Users/me/repo";
    assert!(is_task_worktree(
        "/mnt/cm-host/c/Users/me/repo/.claude/worktrees/cm-lucky-t7k2a",
        repo
    ));
    for other in [
        "/mnt/cm-host/c/Users/me/repo",
        "/mnt/cm-host/c/Users/me/repo/.claude/worktrees/other",
        "/mnt/cm-host/c/Users/me/repo/.claude/worktrees/cm-",
        "/mnt/cm-host/c/Users/me/repo/.claude/worktrees/cm-a/b",
        "/mnt/cm-host/c/Users/me/repo/.claude/worktrees/cm-..",
        "/mnt/cm-host/c/Users/me/repo2/.claude/worktrees/cm-a",
        "/elsewhere/.claude/worktrees/cm-a",
    ] {
        assert!(!is_task_worktree(other, repo), "{other}");
    }
}

/// The relink script with real git, as git in Linux runs it: the worktree keeps working,
/// its back link is untouched, and nothing but its own `.git` file changes.
#[cfg(unix)]
#[test]
fn relinked_worktrees_still_work_with_git() {
    use std::path::Path;
    use std::process::Command;

    let run = |cwd: &Path, args: &[&str]| {
        let output = cm_platform::std_child_output(
            Command::new("git")
                .args(args)
                .current_dir(cwd)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null"),
        )
        .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let relink = |worktree: &Path, repository: &Path| {
        cm_platform::std_child_output(
            Command::new("sh")
                .args(["-c", RELINK, "sh"])
                .arg(worktree)
                .arg(repository),
        )
        .unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let repo = root.join("repo");
    std::fs::create_dir(&repo).unwrap();
    run(&repo, &["init", "-q"]);
    run(
        &repo,
        &[
            "-c",
            "user.email=t@example.invalid",
            "-c",
            "user.name=t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "start",
        ],
    );
    let worktree = repo.join(".claude/worktrees/cm-lucky-t0001");
    run(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "cm/lucky/t0001",
            worktree.to_str().unwrap(),
        ],
    );
    let back = repo.join(".git/worktrees/cm-lucky-t0001/gitdir");
    let back_before = std::fs::read_to_string(&back).unwrap();
    let before: Vec<_> = std::fs::read_dir(&worktree)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();

    assert!(relink(&worktree, &repo).status.success());
    assert_eq!(
        std::fs::read_to_string(worktree.join(".git")).unwrap(),
        "gitdir: ../../../.git/worktrees/cm-lucky-t0001\n"
    );
    assert_eq!(run(&worktree, &["status", "--porcelain"]), "");
    assert_eq!(
        run(&worktree, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(),
        "cm/lucky/t0001"
    );
    assert_eq!(
        std::fs::read_to_string(&back).unwrap(),
        back_before,
        "the back link stays"
    );
    let after: Vec<_> = std::fs::read_dir(&worktree)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(before, after, "no other file appeared");
    // Running it again changes nothing.
    assert!(relink(&worktree, &repo).status.success());
    assert!(run(&repo, &["worktree", "list"]).contains("cm-lucky-t0001"));

    // A link elsewhere, or a `.git` that is a symbolic link, is left alone.
    let elsewhere = repo.join(".claude/worktrees/cm-other");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join(".git"), "gitdir: /somewhere/else/.git\n").unwrap();
    assert!(relink(&elsewhere, &repo).status.success());
    assert_eq!(
        std::fs::read_to_string(elsewhere.join(".git")).unwrap(),
        "gitdir: /somewhere/else/.git\n"
    );
    let linked = repo.join(".claude/worktrees/cm-linked");
    std::fs::create_dir_all(&linked).unwrap();
    let target = root.join("target");
    std::fs::write(
        &target,
        format!("gitdir: {}/.git/worktrees/x\n", repo.display()),
    )
    .unwrap();
    std::os::unix::fs::symlink(&target, linked.join(".git")).unwrap();
    assert!(relink(&linked, &repo).status.success());
    assert!(
        std::fs::read_to_string(&target)
            .unwrap()
            .contains(repo.to_str().unwrap())
    );
}
