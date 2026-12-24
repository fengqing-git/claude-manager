use super::*;

#[test]
fn a_folder_set_aside_names_its_worktree() {
    let worktree = Path::new("/r/.claude/worktrees/cm-lucky-t7k2a-2");
    let aside = Aside::new(worktree).unwrap();
    let name = aside.path.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(
        name.starts_with(".cm-task-aside.cm-lucky-t7k2a-2."),
        "{name}"
    );
    let folder = Path::new("/r/.claude/worktrees");
    assert_eq!(Aside::of(folder, &name), Some(aside.clone()));
    assert!(
        aside
            .kept()
            .to_str()
            .unwrap()
            .starts_with("/r/.claude/worktrees/.cm-task-kept.cm-lucky-t7k2a-2.")
    );
    for other in [
        ".cm-removing-0a1b2c",
        ".cm-task-aside.cm-lucky",
        ".cm-task-aside..0a1b",
        ".cm-task-aside.other-t1.0a1b",
        ".cm-task-aside.cm-a/b.0a1b",
        ".cm-task-kept.cm-lucky-t1.0a1b",
        "cm-lucky-t1",
    ] {
        assert_eq!(Aside::of(folder, other), None, "{other}");
    }
}

/// They are deleted in the background, also between being listed and being looked into.
#[cfg(unix)]
#[test]
fn a_folder_that_is_gone_by_now_holds_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let aside = Aside::of(dir.path(), ".cm-task-aside.cm-lucky-t1.0a1b").unwrap();
    assert_eq!(holds(&aside), Holds::Nothing);
    // It is there, and does not say what is in it.
    std::fs::write(&aside.path, "").unwrap();
    assert_eq!(holds(&aside), Holds::Files);
}

/// The person removes it once its files are back, also between its being listed and looked into.
#[cfg(unix)]
#[tokio::test]
async fn a_kept_folder_that_is_gone_by_now_is_in_the_way_of_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let kept = dir.path().join(".cm-task-kept.cm-lucky-t1.0a1b");
    assert!(remove_if_empty(&kept).await, "it is gone");
    std::fs::create_dir(&kept).unwrap();
    std::fs::write(kept.join("a"), "a").unwrap();
    assert!(!remove_if_empty(&kept).await, "it holds a file");
    std::fs::remove_file(kept.join("a")).unwrap();
    assert!(remove_if_empty(&kept).await, "it is empty");
    assert!(!kept.exists());
    // Nothing is deleted through a link.
    let elsewhere = dir.path().join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, &kept).unwrap();
    assert!(!remove_if_empty(&kept).await, "it is a link");
    assert!(elsewhere.exists());
}

#[cfg(unix)]
#[tokio::test]
async fn files_a_stopped_clean_up_left_aside_go_back_until_git_forgets_the_worktree() {
    use crate::team::integration::tests::local::LocalLinux;

    fn git(cwd: &Path, args: &[&str]) {
        let mut command = std::process::Command::new("git");
        command
            .args(args)
            .current_dir(cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        for (name, value) in crate::team::naming::git_identity("Test", "test") {
            command.env(name, value);
        }
        let output = cm_platform::std_child_output(&mut command).unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    let fixture = crate::team::tests::fixture().await;
    let repository = fixture.root.join("repo");
    std::fs::create_dir(&repository).unwrap();
    git(&repository, &["init", "-q", "-b", "main"]);
    std::fs::write(repository.join("a"), "a").unwrap();
    git(&repository, &["add", "a"]);
    git(&repository, &["commit", "-qm", "First"]);
    let worktree = repository.join(WORKTREES).join("cm-work-t0001");
    git(
        &repository,
        &["worktree", "add", "-q", worktree.to_str().unwrap()],
    );
    std::fs::write(worktree.join("new"), "kept").unwrap();
    let linux = LocalLinux::new();
    let git_here = Git {
        linux: &*linux,
        account: cm_model::InstanceId::generate(),
        origin: "test".into(),
    };
    let aside = Aside::new(&worktree).unwrap();
    let path = |path: &Path| path.to_str().unwrap().to_owned();
    assert!(
        git_here
            .set_aside(&repository, &path(&worktree), &path(&aside.path))
            .await
    );
    assert!(!worktree.join("new").exists());

    fixture.team.put_asides_back(&git_here, &repository).await;
    assert_eq!(
        std::fs::read_to_string(worktree.join("new")).unwrap(),
        "kept"
    );
    assert!(!aside.path.exists());

    // Git no longer lists the worktree: what was set aside for it goes, marked as being
    // deleted in Linux, deleted on this computer.
    let aside = Aside::new(&worktree).unwrap();
    std::fs::create_dir_all(aside.path.join("src")).unwrap();
    std::fs::write(aside.path.join("src/left"), "x").unwrap();
    git(
        &repository,
        &["worktree", "remove", "--force", worktree.to_str().unwrap()],
    );
    fixture.team.put_asides_back(&git_here, &repository).await;
    let name = aside.path.file_name().unwrap().to_str().unwrap();
    let gone = aside
        .path
        .with_file_name(name.replacen(ASIDE_PREFIX, GONE_PREFIX, 1));
    for _ in 0..500 {
        if !aside.path.exists() && !gone.exists() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("what was set aside for a forgotten worktree stays");
}
