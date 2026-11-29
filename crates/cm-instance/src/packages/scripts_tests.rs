//! The scripts run for real with the host's `sh`, against temporary folders; commands that
//! would change a system (apt, dpkg, systemctl) are stand-ins that record what they were asked.

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use super::*;
use crate::packages::lock::Lock;

fn sh(script: &str, path: Option<&str>, envs: &[(&str, &str)], input: &[u8]) -> Output {
    use std::io::Write;
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(script);
    if let Some(path) = path {
        command.env("PATH", path);
    }
    for (name, value) in envs {
        command.env(name, value);
    }
    command
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

fn sources(root: &Path) -> Output {
    let script = SOURCES_SCRIPT.replace("root=/etc/apt", &format!("root='{}'", root.display()));
    sh(&script, None, &[], b"")
}

const CLOUD_IMAGE: &str = "Types: deb deb-src
URIs: mirror+file:///etc/apt/mirrors/debian.list
Suites: trixie trixie-updates trixie-backports
Components: main
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg

Types: deb deb-src
URIs: mirror+file:///etc/apt/mirrors/debian-security.list
Suites: trixie-security
Components: main
Signed-By: /usr/share/keyrings/debian-archive-keyring.gpg
";

#[test]
fn sources_keep_only_binary_indexes_and_a_second_run_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let list = root.path().join("sources.list.d");
    std::fs::create_dir(&list).unwrap();
    let debian = list.join("debian.sources");
    std::fs::write(&debian, CLOUD_IMAGE).unwrap();
    std::fs::set_permissions(&debian, std::fs::Permissions::from_mode(0o640)).unwrap();
    std::fs::write(
        list.join("extra.sources"),
        "# sources only\ntypes:   deb-src\nURIs: https://example.com\nSuites: x\nComponents: main\n\n\
         Types: deb-src\nEnabled: yes\nURIs: https://example.org\nSuites: y\nComponents: main\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("sources.list"),
        "deb http://deb.debian.org/debian trixie main\n  deb-src http://deb.debian.org/debian trixie main\n# deb-src http://old trixie main\n",
    )
    .unwrap();
    std::fs::write(list.join("plain.list"), "deb https://example.com x main\n").unwrap();

    let first = sources(root.path());
    assert!(first.status.success(), "{first:?}");
    let said = String::from_utf8(first.stdout).unwrap();
    assert_eq!(said.lines().count(), 3, "{said}");
    assert!(!said.contains("plain.list"));

    let rewritten = std::fs::read_to_string(&debian).unwrap();
    assert_eq!(
        rewritten,
        CLOUD_IMAGE.replace("Types: deb deb-src", "Types: deb")
    );
    let mode = std::fs::metadata(&debian).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
    assert_eq!(
        std::fs::read_to_string(list.join("extra.sources")).unwrap(),
        "# sources only\ntypes:   deb-src\nEnabled: no\nURIs: https://example.com\nSuites: x\nComponents: main\n\n\
         Types: deb-src\nEnabled: no\nURIs: https://example.org\nSuites: y\nComponents: main\n"
    );
    assert_eq!(
        std::fs::read_to_string(root.path().join("sources.list")).unwrap(),
        "deb http://deb.debian.org/debian trixie main\n#   deb-src http://deb.debian.org/debian trixie main\n# deb-src http://old trixie main\n"
    );

    let second = sources(root.path());
    assert!(second.status.success());
    assert!(second.stdout.is_empty(), "{second:?}");
    // No temporary files are left anywhere.
    let leftovers: Vec<_> = std::fs::read_dir(root.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".cm-sources"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn sources_without_any_file_are_fine() {
    let root = tempfile::tempdir().unwrap();
    let output = sources(root.path());
    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty());
}

const MOCK: &str = r#"#!/bin/sh
command=${0##*/}
printf '%s' "$command" >> "$CM_TEST_LOG"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$CM_TEST_LOG"; done
printf '\n' >> "$CM_TEST_LOG"
case "$command" in
    systemctl) exit 3 ;;
    dpkg)
        [ "$1" = --configure ] && exit 0
        # --compare-versions <installed> ge <pinned>: only "9" counts as newer.
        [ "$2" = 9 ]
        ;;
    dpkg-query)
        name=$3
        case " $CM_TEST_NEWER " in *" $name "*) printf 'installed 9'; exit 0 ;; esac
        case " $CM_TEST_INSTALLED " in *" $name "*) printf 'installed'; exit 0 ;; esac
        exit 1
        ;;
    sha256sum)
        [ "$CM_TEST_FAIL" != hash ] || exit 1
        while read -r digest file; do
            [ "$(shasum -a 256 "$file" | cut -d' ' -f1)" = "$digest" ] || exit 1
        done
        ;;
    apt-get)
        [ "$CM_TEST_FAIL" != apt ] || exit 100
        for argument in "$@"; do
            case "$argument" in Dir::Cache::archives=*) ls "${argument#*=}" >> "$CM_TEST_LOG" ;; esac
        done
        CM_TEST_INSTALLED="$CM_TEST_INSTALLED git ncurses-term"
        printf '%s\n' "$CM_TEST_INSTALLED" > "$CM_TEST_ROOT/installed"
        ;;
    apt-mark) ;;
esac
"#;

struct Run {
    output: Output,
    log: String,
}

fn offline(
    packages: &super::super::OfflinePackages,
    fail: &str,
    newer: &str,
) -> (Run, tempfile::TempDir) {
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    for name in [
        "systemctl",
        "dpkg",
        "dpkg-query",
        "sha256sum",
        "apt-get",
        "apt-mark",
    ] {
        let path = bin.join(name);
        std::fs::write(&path, MOCK).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let script = offline_script(packages.pins(), packages.requested()).replace(
        "/run/cm-packages.",
        &format!("{}/cm-packages.", root.path().display()),
    );
    // After apt runs, the stand-in remembers what it installed.
    let script = script.replace(
        "for name in git ncurses-term; do\n    [",
        "[ ! -f \"$CM_TEST_ROOT/installed\" ] || CM_TEST_INSTALLED=$(cat \"$CM_TEST_ROOT/installed\")\nexport CM_TEST_INSTALLED\nfor name in git ncurses-term; do\n    [",
    );
    let log = root.path().join("log");
    let output = sh(
        &script,
        Some(&format!("{}:/usr/bin:/bin", bin.display())),
        &[
            ("CM_TEST_LOG", log.to_str().unwrap()),
            ("CM_TEST_ROOT", root.path().to_str().unwrap()),
            ("CM_TEST_FAIL", fail),
            ("CM_TEST_NEWER", newer),
            ("CM_TEST_INSTALLED", ""),
        ],
        &packages.archive().unwrap(),
    );
    let log = std::fs::read_to_string(log).unwrap_or_default();
    (Run { output, log }, root)
}

fn work_was_removed(root: &Path) -> bool {
    std::fs::read_dir(root).unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("cm-packages.")
    })
}

#[test]
fn offline_install_checks_every_file_then_installs_without_downloading() {
    let directory = tempfile::tempdir().unwrap();
    let packages = super::super::fixture::write(directory.path());
    let (run, root) = offline(&packages, "", "");
    assert!(run.output.status.success(), "{:?}\n{}", run.output, run.log);
    let log = &run.log;
    let position = |needle: &str| {
        log.find(needle)
            .unwrap_or_else(|| panic!("{needle}: {log}"))
    };
    // The archive is read and checked first; only then does the script wait for apt.
    assert!(position("sha256sum") < position("dpkg <--configure> <-a>"));
    assert!(position("dpkg <--configure> <-a>") < position("apt-get"));
    let apt = log
        .lines()
        .find(|line| line.starts_with("apt-get"))
        .unwrap();
    for expected in [
        "<--no-download>",
        "<--no-remove>",
        "<--no-install-recommends>",
        "<APT::Get::allow-downgrades=false>",
        "<APT::Get::allow-change-held-packages=false>",
        "<Acquire::Retries=0>",
        "/files/git_2.47.3-0+deb13u1_arm64.deb>",
        "/files/ncurses-term_6.5+20250216-2_all.deb>",
    ] {
        assert!(apt.contains(expected), "{expected}: {apt}");
    }
    // apt finds the files in its archives folder under its own names.
    assert!(
        log.contains("git_1%3a2.47.3-0+deb13u1_arm64.deb\n"),
        "{log}"
    );
    assert!(
        log.contains("git-man_1%3a2.47.3-0+deb13u1_all.deb\n"),
        "{log}"
    );
    assert!(log.contains("apt-mark <auto> <git-man>"), "{log}");
    assert!(!log.contains("apt-mark <auto> <git>"), "{log}");
    assert!(work_was_removed(root.path()));
}

#[test]
fn offline_install_leaves_newer_packages_alone() {
    let directory = tempfile::tempdir().unwrap();
    let packages = super::super::fixture::write(directory.path());
    let (run, _root) = offline(&packages, "", "git-man");
    assert!(run.output.status.success(), "{}", run.log);
    let apt = run
        .log
        .lines()
        .find(|line| line.starts_with("apt-get"))
        .unwrap();
    assert!(!apt.contains("git-man_"), "{apt}");
    assert!(!run.log.contains("apt-mark <auto> <git-man>"));
}

#[test]
fn a_bad_file_or_a_failed_install_ends_the_script_with_an_error_and_cleans_up() {
    let directory = tempfile::tempdir().unwrap();
    let packages = super::super::fixture::write(directory.path());
    for fail in ["hash", "apt"] {
        let (run, root) = offline(&packages, fail, "");
        assert!(!run.output.status.success(), "{fail}");
        if fail == "hash" {
            assert!(!run.log.contains("apt-get"), "{}", run.log);
        }
        assert!(work_was_removed(root.path()), "{fail}");
    }
}

#[test]
fn every_pinned_package_appears_in_the_real_script() {
    let lock = Lock::compiled().unwrap();
    let script = offline_script(&lock.packages, &lock.requested);
    assert!(script.starts_with("# cm-packages: offline\n"));
    for pin in &lock.packages {
        assert!(
            script.contains(&format!("  {}\n", pin.file)),
            "{}",
            pin.file
        );
        assert!(script.contains(&pin.archive_name()), "{}", pin.file);
    }
    assert!(script.contains("systemctl is-active --quiet apt-daily-upgrade.service &&"));
    assert!(!script.contains("apt-daily.service"));
    let network = network_script(&lock.requested);
    assert!(network.contains("apt-daily.service apt-daily-upgrade.service"));
    assert!(network.contains("install -y --no-install-recommends git ncurses-term\n"));
}

#[test]
fn reads_apt_progress_and_the_download_size() {
    assert_eq!(
        parse_line("cm-download-size 19388124"),
        AptLine::Size(19_388_124)
    );
    assert_eq!(
        parse_line("dlstatus:3:42.5000:Retrieving file 3 of 11 (2min 3s remaining)"),
        AptLine::Percent(42.5)
    );
    assert_eq!(parse_line("dlstatus:1:250:x"), AptLine::Other);
    assert_eq!(parse_line("pmstatus:git:50:Installing git"), AptLine::Other);
    assert_eq!(
        parse_line("Get:1 https://deb.debian.org git"),
        AptLine::Other
    );
    assert_eq!(parse_line("cm-download-size lots"), AptLine::Other);
}

#[test]
fn the_missing_check_names_what_to_install() {
    let bin = tempfile::tempdir().unwrap();
    let stand_in = bin.path().join("dpkg-query");
    std::fs::write(
        &stand_in,
        "#!/bin/sh\n[ \"$3\" = git ] && printf installed\n",
    )
    .unwrap();
    std::fs::set_permissions(&stand_in, std::fs::Permissions::from_mode(0o700)).unwrap();
    let script = missing_script(&["git".into(), "ncurses-term".into()]);
    let path = format!("{}:/usr/bin:/bin", bin.path().display());
    let output = sh(&script, Some(&path), &[], b"");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "ncurses-term\n");
}
