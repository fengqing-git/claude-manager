// The scripts run against stand-ins with /bin/sh.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use sha2::Digest;

use super::scripts::{self, VERSION_SCRIPT, pin_script, version_word};
use super::*;

fn version(text: &str) -> ClaudeVersion {
    ClaudeVersion::parse(text).unwrap()
}

#[test]
fn the_latest_is_the_official_command_and_leaves_a_working_claude_alone() {
    let script = install_script(None);
    assert!(
        script.contains(
            "exec bash -o pipefail -c 'curl --proto =https --proto-redir =https -fsSL https://claude.ai/install.sh | bash'\n"
        )
    );
    assert!(script.starts_with(r#"if "$HOME/.local/bin/claude" --version >/dev/null 2>&1; then"#));
    assert!(!script.contains("sudo"));
}

#[test]
fn a_pinned_release_is_fetched_and_checked_as_the_official_installer_does() {
    let script = install_script(Some(version("2.1.325")));
    assert!(script.starts_with("want='2.1.325'\n# Installs exactly Claude Code $want"));
    // The fake guest knows the installer by the official address.
    assert!(script.contains("https://claude.ai/install.sh"));
    assert!(script.contains(r#"fetch "$base/$want/$platform/claude" "$file""#));
    assert!(script.contains(r#"get -C - -o "$2" "$1""#));
    assert!(script.contains(r#"(cd "$dir" && "$file" install "$want" </dev/null)"#));
    assert!(script.contains("sha256sum -c --status -"));
    assert!(script.contains(r#""$base/$want/manifest.json""#));
    assert!(script.contains(&format!("        exit {UNRELEASED_EXIT}\n")));
    assert!(!script.contains("sudo"));
}

#[test]
fn every_download_is_https_only() {
    for script in [
        install_script(None),
        install_script(Some(version("2.1.325"))),
    ] {
        let mut lines = script
            .lines()
            .filter(|line| line.contains("curl "))
            .peekable();
        assert!(lines.peek().is_some());
        for line in lines {
            assert!(
                line.contains("--proto =https --proto-redir =https"),
                "{line}"
            );
        }
    }
}

#[test]
#[allow(clippy::disallowed_methods)] // A syntax check; the test holds no descriptors.
fn the_scripts_are_valid_shell() {
    for script in [
        install_script(None),
        install_script(Some(version("2.1.330"))),
        pin_script(None),
        pin_script(Some(version("2.1.330"))),
        VERSION_SCRIPT.to_owned(),
    ] {
        let status = Command::new("/bin/sh")
            .args(["-n", "-c", &script])
            .status()
            .unwrap();
        assert!(status.success(), "{script}");
    }
}

/// A folder of stand-ins for what the pinned installer calls, each recording its arguments: a
/// download server that answers `manifest` for manifests and serves a build of the release
/// asked for, and that build, whose `install` puts itself in place as `claude`.
struct Guest {
    directory: tempfile::TempDir,
}

impl Guest {
    /// `installed` is what `claude --version` prints (none: no `claude`); `status` the HTTP
    /// status of the release's manifest; `is_corrupt` serves a build that fails its checksum.
    fn new(installed: Option<&str>, status: &str, is_corrupt: bool) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let guest = Self { directory };
        let bin = guest.path("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(guest.path(".local/bin")).unwrap();
        let record = guest.record();
        guest.program(&bin.join("timeout"), "shift\nexec \"$@\"\n");
        guest.program(&bin.join("sha256sum"), "exec shasum -a 256 \"$@\"\n");
        if let Some(installed) = installed {
            guest.program(
                &guest.path(".local/bin/claude"),
                &claude(installed, &record),
            );
        }
        guest.write_server(status, is_corrupt);
        guest
    }

    fn record(&self) -> String {
        format!(
            "printf '%s\\n' \"$(basename \"$0\") $*\" >> '{}'\n",
            self.path("calls").display()
        )
    }

    /// `curl`: the status for `-w`, a build for `-o`, the manifest otherwise. The builds are
    /// written per release once asked for, with the manifest's checksum of each.
    fn write_server(&self, status: &str, is_corrupt: bool) {
        let builds = self.path("builds");
        std::fs::create_dir_all(&builds).unwrap();
        let record = self.record();
        for release in ["2.1.325", "2.1.330"] {
            let build = format!("#!/bin/sh\n{}", claude(release, &record));
            std::fs::write(builds.join(release), &build).unwrap();
            let digest = sha2::Sha256::digest(build.as_bytes());
            let checksum: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
            let manifest = format!(
                r#"{{"version":"{release}","platforms":{{"linux-x64":{{"checksum":"{checksum}","size":{size}}},"linux-arm64":{{"checksum":"{checksum}","size":{size}}}}}}}"#,
                size = build.len()
            );
            std::fs::write(builds.join(format!("{release}.json")), manifest).unwrap();
        }
        std::fs::write(builds.join("latest"), "2.1.331\n").unwrap();
        let tamper = if is_corrupt {
            "echo extra >> \"$out\"\n"
        } else {
            ""
        };
        self.program(
            &self.path("bin/curl"),
            &format!(
                r#"{record}url=; out=; code=
while [ "$#" -gt 0 ]; do
    case "$1" in
    -o) out=$2; shift ;;
    -w) code=yes; shift ;;
    -*) ;;
    *) url=$1 ;;
    esac
    shift
done
release=$(printf '%s' "$url" | sed -n 's|.*/claude-code-releases/\([0-9.]*\)/.*|\1|p')
if [ -n "$code" ]; then printf '%s' '{status}'; exit 0; fi
case "$url" in
*/latest) cat '{builds}/latest' 2>/dev/null || exit 22 ;;
*.zst) exit 22 ;;
*/claude) cp '{builds}/'"$release" "$out"; {tamper}exit 0 ;;
*/manifest.json) cat '{builds}/'"$release.json" ;;
*) exit 22 ;;
esac
"#,
                builds = builds.display(),
            ),
        );
    }

    fn path(&self, relative: &str) -> std::path::PathBuf {
        self.directory.path().join(relative)
    }

    fn program(&self, path: &Path, body: &str) {
        std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[allow(clippy::disallowed_methods)] // Our own script against stand-ins; nothing to leak.
    fn install(&self, pinned: &str) -> (Option<i32>, Vec<String>) {
        self.install_with(pinned, false)
    }

    #[allow(clippy::disallowed_methods)] // Our own script against stand-ins; nothing to leak.
    fn install_with(&self, pinned: &str, keeps_launcher: bool) -> (Option<i32>, Vec<String>) {
        let mut command = Command::new("/bin/sh");
        if keeps_launcher {
            command.env("KEEPS_LAUNCHER", "1");
        }
        let status = command
            .args(["-c", &install_script(Some(version(pinned)))])
            .env("HOME", self.directory.path())
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.path("bin").display()),
            )
            .output()
            .unwrap()
            .status;
        let calls = std::fs::read_to_string(self.path("calls")).unwrap_or_default();
        (
            status.code(),
            calls.lines().map(str::to_owned).collect::<Vec<_>>(),
        )
    }

    fn installed(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.path(".local/bin/claude")).ok()?;
        text.split('\'')
            .nth(1)
            .map(|said| said.replace(" (Claude Code)", ""))
    }

    fn downloads(&self) -> Vec<String> {
        std::fs::read_dir(self.path(".claude/downloads"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// A `claude` of `release`: says its version, and `install` keeps it among the versions and
/// points the launcher at it, unless it was kept already (as the real one leaves it then) or
/// `KEEPS_LAUNCHER` is set.
fn claude(release: &str, record: &str) -> String {
    format!(
        r#"if [ "$1" = --version ]; then echo '{release} (Claude Code)'; exit 0; fi
{record}if [ "$1" = install ]; then
    versions="$HOME/.local/share/claude/versions"
    mkdir -p "$versions"
    [ -f "$versions/{release}" ] && exit 0
    cp "$0" "$versions/{release}"
    [ -n "${{KEEPS_LAUNCHER:-}}" ] || ln -sfn "$versions/{release}" "$HOME/.local/bin/claude"
fi
"#
    )
}

#[test]
fn the_pinned_release_already_installed_is_left_alone() {
    let guest = Guest::new(Some("2.1.325"), "200", false);
    let (code, calls) = guest.install("2.1.325");
    assert_eq!(code, Some(0));
    assert!(calls.is_empty(), "{calls:?}");
}

#[test]
fn another_installed_version_is_replaced_by_the_pinned_build() {
    let guest = Guest::new(Some("2.1.331"), "200", false);
    let (code, calls) = guest.install("2.1.325");
    assert_eq!(code, Some(0), "{calls:?}");
    assert_eq!(guest.installed().as_deref(), Some("2.1.325"));
    let platform = platform();
    assert!(
        calls
            .iter()
            .any(|call| call.ends_with(&format!("/2.1.325/{platform}/claude"))),
        "{calls:?}"
    );
    assert_eq!(
        calls.last(),
        Some(&format!("claude-2.1.325-{platform} install 2.1.325"))
    );
    assert!(guest.downloads().is_empty(), "the download is removed");
}

#[test]
fn a_new_account_gets_the_pinned_build_without_the_latest() {
    let guest = Guest::new(None, "200", false);
    let (code, calls) = guest.install("2.1.330");
    assert_eq!(code, Some(0), "{calls:?}");
    assert_eq!(guest.installed().as_deref(), Some("2.1.330"));
    assert!(
        !calls
            .iter()
            .any(|call| call.contains("/latest") || call.contains("install.sh")),
        "{calls:?}"
    );
}

#[test]
fn a_kept_build_of_the_release_is_linked_again_without_a_download() {
    let guest = Guest::new(Some("2.1.331"), "200", false);
    let versions = guest.path(".local/share/claude/versions");
    std::fs::create_dir_all(&versions).unwrap();
    std::fs::copy(guest.path("builds/2.1.325"), versions.join("2.1.325")).unwrap();
    std::fs::set_permissions(
        versions.join("2.1.325"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let (code, calls) = guest.install("2.1.325");
    assert_eq!(code, Some(0), "{calls:?}");
    assert_eq!(guest.installed().as_deref(), Some("2.1.325"));
    assert!(
        !calls
            .iter()
            .any(|call| call.ends_with("/claude") || call.contains(" install ")),
        "{calls:?}"
    );
    let launcher = std::fs::read_link(guest.path(".local/bin/claude")).unwrap();
    assert_eq!(launcher, versions.join("2.1.325"));
}

#[test]
fn a_kept_build_that_does_not_match_is_replaced_by_a_download() {
    let guest = Guest::new(Some("2.1.331"), "200", false);
    let versions = guest.path(".local/share/claude/versions");
    std::fs::create_dir_all(&versions).unwrap();
    std::fs::write(versions.join("2.1.325"), "#!/bin/sh\necho damaged\n").unwrap();
    let (code, calls) = guest.install("2.1.325");
    // The stand-in, like the real one, leaves a version it finds kept alone: nothing to link.
    assert_eq!(code, Some(1), "{calls:?}");
    assert!(
        calls.iter().any(|call| call.ends_with("/claude")),
        "{calls:?}"
    );
    assert_eq!(guest.installed().as_deref(), Some("2.1.331"));
}

#[test]
fn a_launcher_left_on_another_version_is_pointed_at_the_release() {
    let guest = Guest::new(Some("2.1.331"), "200", false);
    let (code, calls) = guest.install_with("2.1.325", true);
    assert_eq!(code, Some(0), "{calls:?}");
    assert_eq!(guest.installed().as_deref(), Some("2.1.325"));
}

#[test]
fn a_build_that_does_not_match_its_manifest_is_not_installed() {
    let guest = Guest::new(Some("2.1.331"), "200", true);
    let (code, calls) = guest.install("2.1.325");
    assert_eq!(code, Some(1));
    assert_eq!(guest.installed().as_deref(), Some("2.1.331"));
    assert!(
        !calls.iter().any(|call| call.contains(" install ")),
        "{calls:?}"
    );
    assert!(guest.downloads().is_empty(), "the bad download is removed");
}

#[test]
fn a_release_that_does_not_exist_changes_nothing() {
    let guest = Guest::new(Some("2.1.331"), "404", false);
    let (code, calls) = guest.install("2.1.999");
    assert_eq!(code, Some(UNRELEASED_EXIT as i32));
    assert_eq!(
        calls.len(),
        2,
        "the manifest and the latest were asked: {calls:?}"
    );
    assert!(
        calls[1].ends_with("/claude-code-releases/latest"),
        "{calls:?}"
    );
    assert_eq!(guest.installed().as_deref(), Some("2.1.331"));
}

#[test]
fn a_missing_release_older_than_the_latest_is_an_ordinary_failure() {
    let guest = Guest::new(Some("2.1.331"), "404", false);
    let (code, _) = guest.install("2.1.330");
    assert_eq!(code, Some(1), "tried again later, not taken for unreleased");
}

#[test]
fn a_404_is_not_believed_without_a_latest_from_the_server() {
    let guest = Guest::new(Some("2.1.331"), "404", false);
    std::fs::write(guest.path("builds/latest"), "<html>blocked</html>").unwrap();
    let (code, _) = guest.install("2.1.999");
    assert_eq!(code, Some(1));
    std::fs::remove_file(guest.path("builds/latest")).unwrap();
    let (code, _) = guest.install("2.1.999");
    assert_eq!(code, Some(1));
}

fn platform() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "linux-arm64"
    } else {
        "linux-x64"
    }
}

#[test]
fn other_releases_files_go_and_this_ones_partial_download_is_continued() {
    let guest = Guest::new(Some("2.1.331"), "200", false);
    let downloads = guest.path(".claude/downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    let ours = downloads.join(format!("claude-2.1.325-{}", platform()));
    let build = std::fs::read(guest.path("builds/2.1.325")).unwrap();
    std::fs::write(&ours, &build[..build.len() / 2]).unwrap();
    for stale in ["claude-2.1.200-linux-arm64.zst", "claude-2.1.332-linux-x64"] {
        std::fs::write(downloads.join(stale), "old").unwrap();
    }
    std::fs::write(downloads.join("notes.txt"), "mine").unwrap();
    let (code, calls) = guest.install("2.1.325");
    assert_eq!(code, Some(0), "{calls:?}");
    assert!(
        calls
            .iter()
            .any(|call| call.contains("-C - -o") && call.ends_with("/claude")),
        "{calls:?}"
    );
    assert_eq!(guest.downloads(), ["notes.txt"]);
    assert_eq!(guest.installed().as_deref(), Some("2.1.325"));
}

#[test]
fn a_checked_build_left_by_a_failed_attempt_is_not_downloaded_again() {
    let guest = Guest::new(Some("2.1.331"), "200", false);
    let downloads = guest.path(".claude/downloads");
    std::fs::create_dir_all(&downloads).unwrap();
    std::fs::copy(
        guest.path("builds/2.1.325"),
        downloads.join(format!("claude-2.1.325-{}", platform())),
    )
    .unwrap();
    let (code, calls) = guest.install("2.1.325");
    assert_eq!(code, Some(0), "{calls:?}");
    assert!(
        !calls.iter().any(|call| call.ends_with("/claude")),
        "{calls:?}"
    );
    assert_eq!(guest.installed().as_deref(), Some("2.1.325"));
}

#[test]
fn an_unanswered_status_still_tries_to_install() {
    // No answer is not "no such release": the attempt goes on and fails or is retried as usual.
    let guest = Guest::new(Some("2.1.331"), "000", false);
    let (code, _) = guest.install("2.1.330");
    assert_eq!(code, Some(0));
    assert_eq!(guest.installed().as_deref(), Some("2.1.330"));
}

#[test]
#[allow(clippy::disallowed_methods)] // Our own root script against a scratch folder.
fn the_pin_and_its_ssh_environment_are_written_once_and_removed_without_a_pin() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("cm/claude-version");
    let environment = directory.path().join("environment");
    let run = |pinned: Option<&str>| {
        let script = pin_script(pinned.map(version))
            .replace(cm_guest::assets::CLAUDE_PIN, file.to_str().unwrap())
            .replace(
                &format!("'{}'", scripts::PAM_ENVIRONMENT),
                &format!("'{}'", environment.display()),
            );
        let status = Command::new("/bin/sh")
            .args(["-c", &script])
            .status()
            .unwrap();
        assert!(status.success());
    };
    let ours = format!(
        "{}\n{}\n",
        scripts::PAM_ENVIRONMENT_NOTE,
        scripts::PAM_ENVIRONMENT_LINE
    );
    // Someone's own settings, the last without a newline.
    std::fs::write(&environment, "LANG=C.UTF-8\nEDITOR=vim").unwrap();
    run(Some("2.1.325"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "2.1.325\n");
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644);
    assert_eq!(
        std::fs::read_to_string(&environment).unwrap(),
        format!("LANG=C.UTF-8\nEDITOR=vim\n{ours}")
    );
    let environment_mode = std::fs::metadata(&environment)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(environment_mode, 0o644);
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();
    let environment_written = std::fs::metadata(&environment).unwrap().modified().unwrap();
    run(Some("2.1.325"));
    assert_eq!(
        std::fs::metadata(&file).unwrap().modified().unwrap(),
        written
    );
    assert_eq!(
        std::fs::metadata(&environment).unwrap().modified().unwrap(),
        environment_written,
        "nothing written when nothing differs"
    );
    run(Some("2.1.330"));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "2.1.330\n");
    assert_eq!(
        std::fs::read_to_string(&environment)
            .unwrap()
            .matches(scripts::PAM_ENVIRONMENT_LINE)
            .count(),
        1
    );
    run(None);
    assert!(!file.exists());
    assert_eq!(
        std::fs::read_to_string(&environment).unwrap(),
        "LANG=C.UTF-8\nEDITOR=vim\n"
    );
    run(None);
    assert!(!file.exists());

    // A line of the user's own stays; only the one after Claude Manager's note is ours.
    std::fs::write(&environment, "DISABLE_AUTOUPDATER=1\n").unwrap();
    run(Some("2.1.325"));
    run(None);
    assert_eq!(
        std::fs::read_to_string(&environment).unwrap(),
        "DISABLE_AUTOUPDATER=1\n"
    );
    // Without the file, a pin creates it.
    std::fs::remove_file(&environment).unwrap();
    run(Some("2.1.325"));
    assert_eq!(std::fs::read_to_string(&environment).unwrap(), ours);
}

#[test]
fn reads_only_plausible_versions() {
    assert_eq!(
        version_word("2.1.325 (Claude Code)\n").as_deref(),
        Some("2.1.325")
    );
    assert_eq!(version_word("2.1.300\nmore").as_deref(), Some("2.1.300"));
    assert_eq!(version_word(""), None);
    assert_eq!(version_word("sh: claude: not found"), None);
    assert_eq!(version_word(&"9".repeat(49)), None);
    assert_eq!(version_word("2.1.325\u{1b}[0m"), None);
}

#[test]
fn a_boot_is_as_pinned_only_when_the_running_version_is_the_pinned_one() {
    let state = |installed: Option<&str>, pinned: Option<&str>| ClaudeCodeState {
        version: installed.map(str::to_owned),
        pinned: pinned.map(version),
    };
    assert!(state(None, None).is_as_pinned());
    assert!(state(Some("2.1.331"), None).is_as_pinned());
    assert!(state(Some("2.1.325"), Some("2.1.325")).is_as_pinned());
    assert!(!state(Some("2.1.331"), Some("2.1.325")).is_as_pinned());
    assert!(!state(None, Some("2.1.325")).is_as_pinned());
}
