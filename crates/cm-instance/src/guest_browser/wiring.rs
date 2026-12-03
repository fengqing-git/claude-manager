//! The root scripts that write and remove the guest browser's wiring:
//!
//! - the marker `/etc/cm/browser`, which makes `open-url` hand links to the app for that Chrome;
//! - `open-url` as the system's default for web links and HTML, never Chrome itself: a Chrome
//!   started by another display session would take its windows there;
//! - Chrome's managed policy: it neither stays on after its last window nor asks to be the
//!   default browser.
//!
//! Each starts with a `# cm-browser:` line. `root` is empty in production and a scratch folder
//! in the tests.

use cm_guest::{GuestClient, RunOpts};

use crate::error::{InstanceError, Result, excerpt};

const MARKER_PATH: &str = "/etc/cm/browser";
const ENTRY_PATH: &str = "/usr/share/applications/cm-open-url.desktop";
const MIMEAPPS_PATH: &str = "/etc/xdg/mimeapps.list";
const POLICY_PATH: &str = "/etc/opt/chrome/policies/managed/claude-manager.json";
const OPENER: &str = "/usr/local/libexec/cm/open-url";
const ENTRY: &str = "[Desktop Entry]
Type=Application
Name=Claude Manager browser
Exec=/usr/local/libexec/cm/open-url %u
Terminal=false
NoDisplay=true
MimeType=x-scheme-handler/http;x-scheme-handler/https;text/html;
";
const POLICY: &str = "{
  \"BackgroundModeEnabled\": false,
  \"DefaultBrowserSettingEnabled\": false
}
";
/// Puts our three defaults first under `[Default Applications]`, in place of any others for
/// them, and keeps everything else.
const ADD_DEFAULTS: &str = r#"
function ours() {
    print "x-scheme-handler/http=cm-open-url.desktop"
    print "x-scheme-handler/https=cm-open-url.desktop"
    print "text/html=cm-open-url.desktop"
}
/^\[/ {
    inside = ($0 == "[Default Applications]")
    print
    if (inside && !done) { ours(); done = 1 }
    next
}
inside && /^(x-scheme-handler\/https?|text\/html)[ \t]*=/ { next }
{ print }
END { if (!done) { print "[Default Applications]"; ours() } }
"#;
/// Takes our own lines out again.
const REMOVE_DEFAULTS: &str = r#"
/^\[/ { inside = ($0 == "[Default Applications]") }
inside && /^(x-scheme-handler\/https?|text\/html)=cm-open-url\.desktop$/ { next }
{ print }
"#;
const ALTERNATIVES: &str = "x-www-browser gnome-www-browser";
/// Above the 200 Google Chrome's package registers itself with.
const PRIORITY: u32 = 300;
const DELIMITER: &str = "CM_BROWSER_END";

/// Writes (`enabled`) or removes the wiring.
pub(super) async fn write(client: &GuestClient, enabled: bool) -> Result<()> {
    let script = match enabled {
        true => wire_script(""),
        false => unwire_script(""),
    };
    let output = client.run(&script, RunOpts::sudo()).await?;
    if output.status.is_success() {
        Ok(())
    } else {
        Err(InstanceError::GuestCommand {
            action: "setting Linux's browser",
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        })
    }
}

/// Takes the wiring off a Linux that came with it (a disk from a computer whose accounts had
/// the guest browser). Nothing happens without our marker.
pub(super) async fn remove_leftover(client: &GuestClient) -> Result<()> {
    let output = client.run(&leftover_script(""), RunOpts::sudo()).await?;
    if output.status.is_success() {
        Ok(())
    } else {
        Err(InstanceError::GuestCommand {
            action: "setting Linux's browser",
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        })
    }
}

fn leftover_script(root: &str) -> String {
    let marker = cm_guest::quote(&format!("{root}{MARKER_PATH}"));
    format!(
        "# cm-browser: leftover\n[ -f {marker} ] || exit 0\n{}",
        unwire_script(root)
    )
}

/// The marker goes last: once it is there, so is everything it stands for.
fn wire_script(root: &str) -> String {
    format!(
        r#"# cm-browser: wire
set -eu
umask 022
root={root}
install -d -m 0755 "$root/etc/cm" "$root/etc/xdg" "$root{entry_folder}" "$root{policy_folder}"
place() {{
    chmod 0644 "$root$1.tmp"
    mv -f "$root$1.tmp" "$root$1"
}}
cat > "$root{ENTRY_PATH}.tmp" <<'{DELIMITER}'
{ENTRY}{DELIMITER}
place {ENTRY_PATH}
cat > "$root{POLICY_PATH}.tmp" <<'{DELIMITER}'
{POLICY}{DELIMITER}
place {POLICY_PATH}
current="$root{MIMEAPPS_PATH}"
[ -f "$current" ] || current=/dev/null
awk {add} "$current" > "$root{MIMEAPPS_PATH}.tmp"
place {MIMEAPPS_PATH}
# What starts "a browser" by these names must not start Chrome itself either.
if command -v update-alternatives >/dev/null 2>&1; then
    for name in {ALTERNATIVES}; do
        update-alternatives --quiet --install "/usr/bin/$name" "$name" {OPENER} {PRIORITY} ||
            echo "cannot register $name" >&2
    done
fi
printf 'chrome\n' > "$root{MARKER_PATH}.tmp"
place {MARKER_PATH}
"#,
        root = cm_guest::quote(root),
        entry_folder = folder_of(ENTRY_PATH),
        policy_folder = folder_of(POLICY_PATH),
        add = cm_guest::quote(ADD_DEFAULTS),
    )
}

fn unwire_script(root: &str) -> String {
    format!(
        r#"# cm-browser: unwire
set -eu
umask 022
root={root}
rm -f -- "$root{MARKER_PATH}" "$root{ENTRY_PATH}" "$root{POLICY_PATH}"
if [ -f "$root{MIMEAPPS_PATH}" ]; then
    awk {remove} "$root{MIMEAPPS_PATH}" > "$root{MIMEAPPS_PATH}.tmp"
    if grep -qv -e '^[[:space:]]*$' -e '^\[Default Applications\]$' "$root{MIMEAPPS_PATH}.tmp"; then
        chmod 0644 "$root{MIMEAPPS_PATH}.tmp"
        mv -f "$root{MIMEAPPS_PATH}.tmp" "$root{MIMEAPPS_PATH}"
    else
        rm -f -- "$root{MIMEAPPS_PATH}.tmp" "$root{MIMEAPPS_PATH}"
    fi
fi
if command -v update-alternatives >/dev/null 2>&1; then
    for name in {ALTERNATIVES}; do
        update-alternatives --quiet --remove "$name" {OPENER} 2>/dev/null || true
    done
fi
"#,
        root = cm_guest::quote(root),
        remove = cm_guest::quote(REMOVE_DEFAULTS),
    )
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("/", |(folder, _)| folder)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

    use super::*;

    struct Scratch {
        directory: tempfile::TempDir,
    }

    impl Scratch {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let bin = directory.path().join("bin");
            std::fs::create_dir_all(&bin).unwrap();
            let mock = bin.join("update-alternatives");
            std::fs::write(&mock, "#!/bin/sh\necho \"$*\" >> \"$CM_TEST_LOG\"\n").unwrap();
            std::fs::set_permissions(&mock, std::fs::Permissions::from_mode(0o700)).unwrap();
            Self { directory }
        }

        fn path(&self, linux: &str) -> PathBuf {
            self.directory
                .path()
                .join("root")
                .join(linux.trim_start_matches('/'))
        }

        fn run(&self, script: impl Fn(&str) -> String) -> String {
            let root = self.directory.path().join("root");
            let log = self.directory.path().join("log");
            let _ = std::fs::remove_file(&log);
            let mut command = Command::new("/bin/sh");
            command
                .arg("-c")
                .arg(script(root.to_str().unwrap()))
                .env(
                    "PATH",
                    format!(
                        "{}:/usr/bin:/bin",
                        self.directory.path().join("bin").display()
                    ),
                )
                .env("CM_TEST_LOG", &log)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            let output = cm_platform::spawn_std_child(&mut command)
                .unwrap()
                .wait_with_output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            std::fs::read_to_string(log).unwrap_or_default()
        }

        fn read(&self, linux: &str) -> String {
            std::fs::read_to_string(self.path(linux)).unwrap()
        }
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    const DEFAULTS: &str = "[Default Applications]\nx-scheme-handler/http=cm-open-url.desktop\nx-scheme-handler/https=cm-open-url.desktop\ntext/html=cm-open-url.desktop\n";

    #[test]
    fn makes_open_url_the_default_for_web_pages_never_chrome() {
        let scratch = Scratch::new();
        let log = scratch.run(wire_script);
        assert_eq!(scratch.read(MARKER_PATH), "chrome\n");
        assert_eq!(scratch.read(MIMEAPPS_PATH), DEFAULTS);
        assert_eq!(scratch.read(ENTRY_PATH), ENTRY);
        assert!(ENTRY.contains(&format!("\nExec={OPENER} %u\n")));
        assert!(!scratch.read(MIMEAPPS_PATH).contains("google-chrome"));
        let policy: serde_json::Value = serde_json::from_str(&scratch.read(POLICY_PATH)).unwrap();
        assert_eq!(
            policy,
            serde_json::json!({"BackgroundModeEnabled": false, "DefaultBrowserSettingEnabled": false})
        );
        for path in [MARKER_PATH, ENTRY_PATH, MIMEAPPS_PATH, POLICY_PATH] {
            assert_eq!(mode(&scratch.path(path)), 0o644, "{path}");
        }
        assert_eq!(
            log,
            format!(
                "--quiet --install /usr/bin/x-www-browser x-www-browser {OPENER} 300\n--quiet --install /usr/bin/gnome-www-browser gnome-www-browser {OPENER} 300\n"
            )
        );
        // Every boot writes it again.
        scratch.run(wire_script);
        assert_eq!(scratch.read(MIMEAPPS_PATH), DEFAULTS);

        let log = scratch.run(unwire_script);
        for path in [MARKER_PATH, ENTRY_PATH, MIMEAPPS_PATH, POLICY_PATH] {
            assert!(!scratch.path(path).exists(), "{path}");
        }
        assert!(
            log.contains(&format!("--remove x-www-browser {OPENER}")),
            "{log}"
        );
        scratch.run(unwire_script);
    }

    #[test]
    fn other_defaults_stay_as_they_are() {
        let scratch = Scratch::new();
        std::fs::create_dir_all(scratch.path("/etc/xdg")).unwrap();
        std::fs::write(
            scratch.path(MIMEAPPS_PATH),
            "[Added Associations]\ntext/html=editor.desktop\n[Default Applications]\ntext/html=google-chrome.desktop\nx-scheme-handler/claude=claude.desktop\n",
        )
        .unwrap();
        scratch.run(wire_script);
        assert_eq!(
            scratch.read(MIMEAPPS_PATH),
            format!(
                "[Added Associations]\ntext/html=editor.desktop\n{DEFAULTS}x-scheme-handler/claude=claude.desktop\n"
            )
        );
        scratch.run(unwire_script);
        assert_eq!(
            scratch.read(MIMEAPPS_PATH),
            "[Added Associations]\ntext/html=editor.desktop\n[Default Applications]\nx-scheme-handler/claude=claude.desktop\n"
        );
    }

    #[test]
    fn leftover_wiring_goes_only_where_the_marker_is() {
        let scratch = Scratch::new();
        assert_eq!(scratch.run(leftover_script), "");
        scratch.run(wire_script);
        scratch.run(leftover_script);
        for path in [MARKER_PATH, ENTRY_PATH, MIMEAPPS_PATH, POLICY_PATH] {
            assert!(!scratch.path(path).exists(), "{path}");
        }
    }

    #[test]
    fn the_scripts_name_themselves() {
        assert!(leftover_script("").starts_with("# cm-browser: leftover\n"));
        assert!(wire_script("").starts_with("# cm-browser: wire\n"));
        assert!(unwire_script("").starts_with("# cm-browser: unwire\n"));
        for text in [ENTRY, POLICY] {
            assert!(!text.lines().any(|line| line == DELIMITER));
        }
    }
}
