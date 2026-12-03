//! Where the install and update scripts run in Linux: a transient systemd scope of their own,
//! so that an attempt that is ended stops with everything it started. Ending the run only
//! kills its `sudo`, which cannot pass SIGKILL on; the script and apt would go on downloading
//! and hold apt's and dpkg's locks against the next attempt. The scope also holds what apt
//! starts in sessions of their own, such as dpkg. Each desktop app's installation has a scope
//! of its own, so ending one's attempt leaves the other's apt alone.

use std::sync::Arc;
use std::time::Duration;

use cm_guest::RunOpts;
use cm_model::DesktopApp;

use crate::error::{InstanceError, Result, excerpt};
use crate::runtime::Inner;

fn unit(app: DesktopApp) -> &'static str {
    match app {
        DesktopApp::Claude => "cm-desktop-apt",
        DesktopApp::Chrome => "cm-chrome-apt",
    }
}
/// How long the stop waits for the scope's processes to go.
const STOP_WAIT_S: u32 = 30;
const STOP_TIMEOUT: Duration = Duration::from_secs(60);

/// `script` for `sh -c` as root, started in the scope; as it is where systemd cannot run it.
pub(super) fn wrap(app: DesktopApp, script: &str) -> String {
    let script = cm_guest::quote(script);
    let unit = unit(app);
    format!(
        "if command -v systemd-run >/dev/null 2>&1 && [ -d /run/systemd/system ]; then\n    exec systemd-run --scope --quiet --collect --unit={unit} -- sh -c {script}\nfi\nexec sh -c {script}\n"
    )
}

/// Kills whatever runs in the scope and waits for it to be gone, and for systemd to forget
/// the unit, which the next attempt starts again under the same name; prints `stopped`, or
/// `running` when it is still there after the wait.
pub(super) fn stop_script(app: DesktopApp) -> String {
    let unit = unit(app);
    format!(
        r#"# cm-desktop: stop
unit={unit}.scope
command -v systemctl >/dev/null 2>&1 || {{ echo stopped; exit 0; }}
waited=0
while :; do
    case "$(systemctl is-active "$unit" 2>/dev/null)" in
        active|activating|deactivating|reloading|refreshing) ;;
        *) break ;;
    esac
    if [ "$waited" -ge {STOP_WAIT_S} ]; then
        echo running
        exit 0
    fi
    systemctl kill --signal=KILL "$unit" 2>/dev/null || true
    sleep 1
    waited=$((waited + 1))
done
systemctl reset-failed "$unit" 2>/dev/null || true
while [ "$(systemctl show --property=LoadState --value "$unit" 2>/dev/null)" = loaded ]; do
    if [ "$waited" -ge {STOP_WAIT_S} ]; then
        echo running
        exit 0
    fi
    sleep 1
    waited=$((waited + 1))
done
echo stopped
"#
    )
}

/// Ends whatever an earlier attempt, of this daemon or one before it, left in the scope.
/// `false` when something there would not stop.
pub(super) async fn stop(inner: &Arc<Inner>, app: DesktopApp) -> Result<bool> {
    let client = inner.ready_machine()?.connected_client().await?;
    let options = RunOpts {
        sudo: true,
        timeout: STOP_TIMEOUT,
        max_output: 4 * 1024,
        ..RunOpts::default()
    };
    let output = client.run(&stop_script(app), options).await?;
    let answer = output.stdout_text();
    match (output.status.is_success(), answer.trim()) {
        (true, "stopped") => Ok(true),
        (true, "running") => {
            tracing::warn!(instance = %inner.spec.id, app = app.as_str(), "an earlier desktop app install would not stop");
            Ok(false)
        }
        _ => Err(InstanceError::GuestCommand {
            action: match app {
                DesktopApp::Claude => "stopping an earlier Claude Desktop install",
                DesktopApp::Chrome => "stopping an earlier Google Chrome install",
            },
            detail: format!("{:?}: {}", output.status, excerpt(&output.stderr_text())),
        }),
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::{Command, Output, Stdio};

    use super::*;

    /// `systemctl` answers `active` for as many calls as `$CM_TEST_ACTIVE` says, then
    /// `inactive`, and the unit stays loaded for as many `show`s as `$CM_TEST_LOADED` says;
    /// `systemd-run` runs what follows `--`. Both record their arguments.
    const MOCK: &str = r#"#!/bin/sh
command=${0##*/}
printf '%s' "$command" >> "$CM_TEST_LOG"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$CM_TEST_LOG"; done
printf '\n' >> "$CM_TEST_LOG"
case "$command" in
    systemctl)
        if [ "$1" = show ]; then
            left=$(cat "$CM_TEST_LOADED")
            if [ "$left" -gt 0 ]; then
                echo $((left - 1)) > "$CM_TEST_LOADED"
                echo loaded
            else
                echo not-found
            fi
            exit 0
        fi
        [ "$1" = is-active ] || exit 0
        left=$(cat "$CM_TEST_ACTIVE")
        if [ "$left" -gt 0 ]; then
            echo $((left - 1)) > "$CM_TEST_ACTIVE"
            echo active
            exit 0
        fi
        echo inactive
        exit 3
        ;;
    systemd-run)
        while [ "$1" != -- ]; do shift; done
        shift
        exec "$@"
        ;;
    sleep) ;;
esac
"#;

    fn run(folder: &Path, script: &str, active: u32) -> (Output, String) {
        run_loaded(folder, script, active, 0)
    }

    fn run_loaded(folder: &Path, script: &str, active: u32, loaded: u32) -> (Output, String) {
        let bin = folder.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for name in ["systemctl", "systemd-run", "sleep"] {
            let path = bin.join(name);
            std::fs::write(&path, MOCK).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        std::fs::write(folder.join("active"), active.to_string()).unwrap();
        std::fs::write(folder.join("loaded"), loaded.to_string()).unwrap();
        let log = folder.join("log");
        let _ = std::fs::remove_file(&log);
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(script)
            .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
            .env("CM_TEST_LOG", &log)
            .env("CM_TEST_ACTIVE", folder.join("active"))
            .env("CM_TEST_LOADED", folder.join("loaded"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let output = cm_platform::spawn_std_child(&mut command)
            .unwrap()
            .wait_with_output()
            .unwrap();
        (output, std::fs::read_to_string(log).unwrap_or_default())
    }

    #[test]
    fn the_stop_kills_the_whole_scope_until_it_is_gone() {
        let folder = tempfile::tempdir().unwrap();
        let (output, log) = run(folder.path(), &stop_script(DesktopApp::Claude), 2);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "stopped\n");
        let kills: Vec<&str> = log.lines().filter(|line| line.contains("<kill>")).collect();
        assert_eq!(
            kills,
            [
                "systemctl <kill> <--signal=KILL> <cm-desktop-apt.scope>",
                "systemctl <kill> <--signal=KILL> <cm-desktop-apt.scope>",
            ]
        );

        let (output, log) = run(folder.path(), &stop_script(DesktopApp::Claude), 0);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "stopped\n");
        assert!(!log.contains("<kill>"), "nothing to stop: {log}");

        let (output, _) = run(folder.path(), &stop_script(DesktopApp::Claude), 1000);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "running\n",
            "gives up after the wait"
        );

        // Stopped, it waits for systemd to forget the unit before the name is free again.
        let (output, log) = run_loaded(folder.path(), &stop_script(DesktopApp::Claude), 1, 2);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "stopped\n");
        assert!(
            log.contains("systemctl <reset-failed> <cm-desktop-apt.scope>"),
            "{log}"
        );
        assert_eq!(log.matches("<show>").count(), 3, "{log}");
        let (output, _) = run_loaded(folder.path(), &stop_script(DesktopApp::Claude), 0, 1000);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "running\n",
            "a unit systemd keeps is not free"
        );
    }

    #[test]
    fn the_script_runs_in_its_scope_with_its_text_intact() {
        let folder = tempfile::tempdir().unwrap();
        // The scope only applies with systemd running, which the test computer is not.
        let script = wrap(
            DesktopApp::Claude,
            "echo \"it's $0\"; printf '%s\\n' '# cm-desktop: install'",
        )
        .replace("[ -d /run/systemd/system ]", "true");
        let (output, log) = run(folder.path(), &script, 0);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            "it's sh\n# cm-desktop: install\n"
        );
        assert!(
            log.starts_with(
                "systemd-run <--scope> <--quiet> <--collect> <--unit=cm-desktop-apt> <--> <sh> <-c>"
            ),
            "{log}"
        );

        let without = wrap(DesktopApp::Claude, "echo plain");
        let (output, log) = run(folder.path(), &without, 0);
        assert_eq!(String::from_utf8_lossy(&output.stdout), "plain\n");
        assert!(log.is_empty(), "no systemd, no scope: {log}");
    }

    #[test]
    fn google_chrome_installs_in_a_scope_of_its_own() {
        let folder = tempfile::tempdir().unwrap();
        let (_, log) = run(folder.path(), &stop_script(DesktopApp::Chrome), 1);
        assert!(
            log.contains("systemctl <kill> <--signal=KILL> <cm-chrome-apt.scope>"),
            "{log}"
        );
        assert!(!log.contains("cm-desktop-apt"), "{log}");
        let script =
            wrap(DesktopApp::Chrome, "echo chrome").replace("[ -d /run/systemd/system ]", "true");
        let (_, log) = run(folder.path(), &script, 0);
        assert!(log.contains("<--unit=cm-chrome-apt>"), "{log}");
    }
}
