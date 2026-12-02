use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

const SETTINGS: &str = "/etc/cm/shared-folders.gitconfig";
const FILES: usize = 40;

/// What the installer did with `root` as its scratch root and `share` as the share root: its exit
/// code and what it printed.
fn install(root: &Path, share: &str) -> (Option<i32>, String) {
    let script = root.join("install.py");
    std::fs::write(&script, INSTALL).unwrap();
    let mut command = Command::new("python3");
    command
        .arg("-I")
        .arg(&script)
        .arg(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    {
        use std::io::Write;
        let request = serde_json::json!({ "root": share });
        child
            .stdin
            .take()
            .unwrap()
            .write_all(request.to_string().as_bytes())
            .unwrap();
    }
    let output = child.wait_with_output().unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

fn changed(output: &str) -> Vec<String> {
    let answer: serde_json::Value = serde_json::from_str(output.trim()).unwrap();
    answer["changed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap().to_owned())
        .collect()
}

fn scratch() -> (tempfile::TempDir, PathBuf) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().canonicalize().unwrap();
    (folder, path)
}

fn share_root(scratch: &Path) -> String {
    format!("{}/share/", scratch.display())
}

#[test]
fn installs_once_and_keeps_what_the_system_config_held() {
    let (_folder, root) = scratch();
    std::fs::create_dir_all(root.join("etc")).unwrap();
    std::fs::write(root.join("etc/gitconfig"), "[user]\n\tname = Someone\n").unwrap();
    let share = share_root(&root);

    let (code, output) = install(&root, &share);
    assert_eq!(code, Some(0));
    assert_eq!(changed(&output), [SETTINGS, "/etc/gitconfig"]);
    let (code, output) = install(&root, &share);
    assert_eq!(code, Some(0));
    assert!(changed(&output).is_empty(), "{output}");

    let settings = std::fs::read_to_string(root.join(&SETTINGS[1..])).unwrap();
    assert!(settings.contains("\tcheckStat = minimal\n"), "{settings}");
    assert!(settings.contains("\ttrustCtime = false\n"), "{settings}");
    let system = std::fs::read_to_string(root.join("etc/gitconfig")).unwrap();
    assert!(system.starts_with("[user]\n\tname = Someone\n"), "{system}");
    assert!(
        system.contains(&format!(
            "[includeIf \"gitdir:{share}\"]\n\tpath = {}{SETTINGS}\n",
            root.display()
        )),
        "{system}"
    );
    assert_eq!(system.matches("includeIf").count(), 1, "{system}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root.join(&SETTINGS[1..])), 0o644);
        assert_eq!(mode(&root.join("etc/cm")), 0o755);
    }
}

#[test]
fn refuses_a_share_root_that_is_no_plain_folder() {
    for share in [
        "mnt/cm-host/",
        "/mnt/cm-host",
        "/",
        "/mnt/../etc/",
        "/mnt/./cm-host/",
        "/mnt/cm host/",
        "/mnt/\"cm\"/",
        "/mnt/cm-host/\n[core]/",
    ] {
        let (_folder, root) = scratch();
        let (code, _) = install(&root, share);
        assert_eq!(code, Some(2), "{share:?}");
        assert!(!root.join("etc").exists(), "{share:?}");
    }
}

#[cfg(unix)]
#[test]
fn leaves_a_system_config_that_is_a_link_alone() {
    let (_folder, root) = scratch();
    std::fs::create_dir_all(root.join("etc")).unwrap();
    std::fs::write(root.join("elsewhere"), "[user]\n\tname = Someone\n").unwrap();
    std::os::unix::fs::symlink(root.join("elsewhere"), root.join("etc/gitconfig")).unwrap();

    let (code, _) = install(&root, &share_root(&root));

    assert_eq!(code, Some(2));
    assert_eq!(
        std::fs::read_to_string(root.join("elsewhere")).unwrap(),
        "[user]\n\tname = Someone\n"
    );
}

#[test]
fn the_command_names_itself() {
    assert!(command().starts_with("# cm-shared-git: install\npython3 -I -c '"));
}

/// Git as Linux runs it for `root`'s system config, with nothing of this computer's own.
fn git(root: &Path, folder: &Path, arguments: &[&str]) -> String {
    let output = cm_platform::std_child_output(
        Command::new("git")
            .args(arguments)
            .current_dir(folder)
            .env("HOME", root)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", root.join("etc/gitconfig"))
            .env_remove("GIT_CONFIG_NOSYSTEM")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env("LC_ALL", "C"),
    )
    .unwrap();
    assert!(
        output.status.success(),
        "git {arguments:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// A repository whose index was written where its files had other inodes and change times, as
/// Git for Windows writes it for a folder Linux then sees over the share. Its clean filter notes
/// in `reads` every file git reads to compare it with the index.
fn repository_written_elsewhere(root: &Path, place: &Path, reads: &Path) {
    let original = root
        .join("written-elsewhere")
        .join(place.strip_prefix(root).unwrap());
    for index in 0..FILES {
        let path = original.join(format!("part{}/file{index}.txt", index % 4));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("line {index}\n")).unwrap();
    }
    std::fs::write(original.join(".gitattributes"), "*.txt filter=count\n").unwrap();
    git(
        root,
        &original,
        &["-c", "init.defaultBranch=main", "init", "-q"],
    );
    let filter = format!("sh -c 'echo read >> {}; cat'", reads.display());
    git(root, &original, &["config", "filter.count.clean", &filter]);
    // Older than the index, as a working tree is: no entry is racily clean.
    let touched = cm_platform::std_child_output(
        Command::new("sh")
            .arg("-c")
            .arg("find . -name '*.txt' -exec touch -t 202001020304 {} +")
            .current_dir(&original),
    )
    .unwrap();
    assert!(touched.status.success());
    git(root, &original, &["add", "-A"]);
    git(
        root,
        &original,
        &[
            "-c",
            "user.name=Someone",
            "-c",
            "user.email=someone@example.invalid",
            "commit",
            "-qm",
            "files",
        ],
    );
    std::fs::create_dir_all(place.parent().unwrap()).unwrap();
    // New inodes and change times, the same sizes and modification times.
    let copied =
        cm_platform::std_child_output(Command::new("cp").arg("-Rp").arg(&original).arg(place))
            .unwrap();
    assert!(copied.status.success());
}

/// How many files a status like Claude Code's, which never writes the index back, read again.
fn reads_of_status(root: &Path, repository: &Path, reads: &Path) -> usize {
    std::fs::write(reads, "").unwrap();
    let status = git(
        root,
        repository,
        &["--no-optional-locks", "status", "--porcelain"],
    );
    assert_eq!(status, "", "every file is as committed");
    std::fs::read_to_string(reads).unwrap().lines().count()
}

#[test]
fn git_reads_no_shared_file_again_once_installed() {
    let (_folder, root) = scratch();
    let share = share_root(&root);
    let shared = root.join("share/h/project");
    let own = root.join("home/project");
    let reads = root.join("reads.log");
    repository_written_elsewhere(&root, &shared, &reads);
    repository_written_elsewhere(&root, &own, &reads);

    // As each conversation found it: the whole working tree read again, every time.
    assert_eq!(reads_of_status(&root, &shared, &reads), FILES);
    assert_eq!(reads_of_status(&root, &shared, &reads), FILES);

    let (code, _) = install(&root, &share);
    assert_eq!(code, Some(0));

    assert_eq!(reads_of_status(&root, &shared, &reads), 0);
    // A repository on Linux's own disk is compared as before.
    assert_eq!(reads_of_status(&root, &own, &reads), FILES);
}

/// The crew's worktrees and Claude Code's own keep their git folder inside the repository's, and
/// the crew runs git with settings of its own (`-c`), none of which are these.
#[test]
fn a_linked_worktree_of_a_shared_repository_has_the_settings_too() {
    let (_folder, root) = scratch();
    let share = share_root(&root);
    let shared = root.join("share/h/project");
    let own = root.join("home/project");
    let reads = root.join("reads.log");
    repository_written_elsewhere(&root, &shared, &reads);
    repository_written_elsewhere(&root, &own, &reads);
    let worktree = |repository: &Path| {
        let place = repository.join(".claude/worktrees/task");
        git(
            &root,
            repository,
            &[
                "-c",
                "core.hooksPath=/dev/null",
                "worktree",
                "add",
                "-q",
                "--detach",
                place.to_str().unwrap(),
            ],
        );
        place
    };
    let (shared, own) = (worktree(&shared), worktree(&own));

    let (code, _) = install(&root, &share);
    assert_eq!(code, Some(0));

    let setting = |folder: &Path, name: &str| {
        let arguments = [
            "-c",
            "core.hooksPath=/dev/null",
            "config",
            "--default",
            "none",
            "--get",
            name,
        ];
        git(&root, folder, &arguments).trim().to_owned()
    };
    assert_eq!(setting(&shared, "core.checkStat"), "minimal");
    assert_eq!(setting(&shared, "core.trustCtime"), "false");
    assert_eq!(setting(&own, "core.checkStat"), "none");
}
