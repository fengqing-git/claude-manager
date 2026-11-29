//! Remote command lines on Unix servers (Windows ones: `windows`). Claude's command runs as
//! written, in the server user's own shell, as `ssh host '<command>'` would run it. Only the
//! daemon's own wrapping is built here: a fixed POSIX prologue that prints a marker line with
//! the shell's pid (sshd makes the command's shell a session leader, so its process group can
//! be signalled as a whole) and changes folder, then hands the command to `$SHELL`. The marker
//! is read back the same way on both (`marker`).

/// Runs under `/bin/sh` with the folder as `$1` and the command as `$2`. Every `exec` keeps
/// the session leader's pid, so `$$` is the process group the command ends up in.
const PROLOGUE: &str = concat!(
    "echo cm-pid:$$; ",
    r#"if [ -n "$1" ]; then cd -- "$1" || exit 1; fi; "#,
    r#"exec "${SHELL:-/bin/sh}" -c "$2""#
);

/// `text` as one shell word that POSIX shells and fish read back alike: single-quoted runs,
/// with `'` and `\` escaped outside the quotes (fish treats both specially inside them).
pub(super) fn quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    let mut is_open = false;
    for character in text.chars() {
        if matches!(character, '\'' | '\\') {
            if is_open {
                quoted.push('\'');
                is_open = false;
            }
            quoted.push('\\');
            quoted.push(character);
        } else {
            if !is_open {
                quoted.push('\'');
                is_open = true;
            }
            quoted.push(character);
        }
    }
    if is_open {
        quoted.push('\'');
    } else if quoted.is_empty() {
        quoted.push_str("''");
    }
    quoted
}

/// The line sent to the server for `command`. The user's login shell only sees `exec` and
/// quoted words, which sh, bash, zsh and fish read alike. Given `cwd`, the command does not run
/// when the folder cannot be entered.
pub(super) fn wrapped(command: &str, cwd: Option<&str>) -> String {
    format!(
        "exec /bin/sh -c {} cm {} {}",
        quote(PROLOGUE),
        quote(cwd.unwrap_or_default()),
        quote(command)
    )
}

/// `kill -<signal> -<group>` under `/bin/sh`: the whole process group, whatever the login
/// shell.
pub(super) fn kill(signal: &str, group: u32) -> String {
    format!("exec /bin/sh -c {}", quote(&kill_script(signal, group)))
}

/// `TERM` to the whole process group, then `KILL` to what is left after `grace` seconds, in
/// one `/bin/sh`: the login shell only sees `exec` and one quoted word.
pub(super) fn end(group: u32, grace: u64) -> String {
    format!("exec /bin/sh -c {}", quote(&end_script(group, grace)))
}

/// No `--` before the group: dash (Debian's and Ubuntu's `/bin/sh`) takes it for a pid after
/// `-SIGNAL` and sends nothing, and busybox does not skip it after `-s SIGNAL`.
fn kill_script(signal: &str, group: u32) -> String {
    format!("kill -{signal} -{group}")
}

fn end_script(group: u32, grace: u64) -> String {
    format!("kill -TERM -{group} 2>/dev/null; sleep {grace}; kill -KILL -{group} 2>/dev/null; true")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::ssh_servers::tools::launch::Leader;
    #[cfg(unix)]
    use crate::ssh_servers::tools::marker::{Marker, Seen};

    #[test]
    fn quotes_any_text_as_one_word() {
        assert_eq!(quote("plain"), "'plain'");
        assert_eq!(quote(""), "''");
        assert_eq!(quote("it's"), r"'it'\''s'");
        assert_eq!(quote("$HOME `x` \"y\" *"), "'$HOME `x` \"y\" *'");
        assert_eq!(quote(r"a\b"), r"'a'\\'b'");
        assert_eq!(quote("''"), r"\'\'");
    }

    #[test]
    #[cfg(unix)]
    #[allow(clippy::disallowed_methods)] // A test running /bin/sh, not part of the daemon.
    fn the_shell_reads_quoted_words_back_exactly() {
        for text in [
            "it's",
            "a b\nc",
            "$(touch /nonexistent)",
            "'",
            "\\'\\",
            "日本",
        ] {
            let output = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("printf %s {}", quote(text)))
                .output()
                .unwrap();
            assert_eq!(String::from_utf8(output.stdout).unwrap(), text);
        }
    }

    /// A process group of its own that sleeps; ended when dropped, so a failed test leaves
    /// nothing running.
    #[cfg(unix)]
    struct Sleeper(std::process::Child);

    #[cfg(unix)]
    impl Sleeper {
        /// Returns once it runs, with `TERM` ignored if asked.
        #[allow(clippy::disallowed_methods)] // A test starting local processes, not the daemon.
        fn start(is_ignoring_term: bool) -> Self {
            use std::io::BufRead;
            use std::os::unix::process::CommandExt;
            let trap = if is_ignoring_term {
                "trap '' TERM; "
            } else {
                ""
            };
            let mut sleeper = Self(
                std::process::Command::new("/bin/sh")
                    .arg("-c")
                    .arg(format!("{trap}echo ready; exec sleep 600"))
                    .stdout(std::process::Stdio::piped())
                    .stderr(std::process::Stdio::null())
                    .process_group(0)
                    .spawn()
                    .unwrap(),
            );
            let mut line = String::new();
            std::io::BufReader::new(sleeper.0.stdout.as_mut().unwrap())
                .read_line(&mut line)
                .unwrap();
            assert_eq!(line, "ready\n");
            sleeper
        }

        fn group(&self) -> u32 {
            self.0.id()
        }

        /// The signal that ended it, waiting a few seconds at most.
        fn ended_by(&mut self) -> Option<i32> {
            use std::os::unix::process::ExitStatusExt;
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while std::time::Instant::now() < deadline {
                if let Some(status) = self.0.try_wait().unwrap() {
                    return status.signal();
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            None
        }
    }

    #[cfg(unix)]
    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// `/bin/sh` on some server: dash (Debian, Ubuntu), bash, zsh and ksh as sh, busybox
    /// (Alpine). Name, program, arguments ahead of `-c`, whether it is started as `sh`.
    #[cfg(unix)]
    const SYSTEM_SHELLS: [(&str, &str, &[&str], bool); 7] = [
        ("sh", "/bin/sh", &[], false),
        ("dash", "/bin/dash", &[], false),
        ("bash", "/bin/bash", &[], false),
        ("bash --posix", "/bin/bash", &["--posix"], false),
        ("zsh as sh", "/bin/zsh", &[], true),
        ("ksh", "/bin/ksh", &[], false),
        ("busybox sh", "/bin/busybox", &["sh"], false),
    ];

    #[test]
    #[cfg(unix)]
    #[allow(clippy::disallowed_methods)] // A test running local shells, not part of the daemon.
    fn every_system_shell_signals_and_ends_a_whole_group() {
        use std::os::unix::process::CommandExt;
        for (name, program, arguments, is_sh) in SYSTEM_SHELLS {
            if !std::path::Path::new(program).exists() {
                continue;
            }
            let run = |script: String| {
                let mut shell = std::process::Command::new(program);
                shell.args(arguments);
                if is_sh {
                    shell.arg0("sh");
                }
                shell.arg("-c").arg(script).status().unwrap()
            };
            let mut plain = Sleeper::start(false);
            assert!(run(kill_script("TERM", plain.group())).success(), "{name}");
            assert_eq!(plain.ended_by(), Some(15), "{name}");
            let mut stubborn = Sleeper::start(true);
            assert!(run(end_script(stubborn.group(), 0)).success(), "{name}");
            assert_eq!(stubborn.ended_by(), Some(9), "{name}");
        }
    }

    #[test]
    #[cfg(unix)]
    #[allow(clippy::disallowed_methods)] // A test running local shells, not part of the daemon.
    fn ending_a_group_kills_what_ignores_term_whatever_the_login_shell() {
        for shell in ["/bin/sh", "/bin/bash", "/bin/zsh", "/opt/homebrew/bin/fish"] {
            if !std::path::Path::new(shell).exists() {
                continue;
            }
            let mut stubborn = Sleeper::start(true);
            let status = std::process::Command::new(shell)
                .arg("-c")
                .arg(end(stubborn.group(), 0))
                .status()
                .unwrap();
            assert!(status.success(), "{shell}");
            assert_eq!(stubborn.ended_by(), Some(9), "{shell}");
            let mut plain = Sleeper::start(false);
            let status = std::process::Command::new(shell)
                .arg("-c")
                .arg(kill("INT", plain.group()))
                .status()
                .unwrap();
            assert!(status.success(), "{shell}");
            assert_eq!(plain.ended_by(), Some(2), "{shell}");
        }
    }

    #[test]
    fn wraps_with_the_marker_and_a_quoted_folder() {
        let line = wrapped("make\nmake test", Some("/srv/it's"));
        assert!(line.starts_with("exec /bin/sh -c 'echo cm-pid:$$; "));
        assert!(line.ends_with(" cm '/srv/it'\\''s' 'make\nmake test'"));
        assert!(wrapped("ls", None).ends_with(" cm '' 'ls'"));
        assert_eq!(kill("TERM", 42), "exec /bin/sh -c 'kill -TERM -42'");
    }

    #[test]
    #[cfg(unix)]
    #[allow(clippy::disallowed_methods)] // A test running local shells, not part of the daemon.
    fn every_installed_login_shell_runs_the_command_as_written() {
        let command = r#"printf '%s|' "it's" 'a\b'; echo"#;
        let shells = [
            "/bin/sh",
            "/bin/bash",
            "/bin/zsh",
            "/opt/homebrew/bin/fish",
            "/usr/bin/fish",
        ];
        for shell in shells {
            if !std::path::Path::new(shell).exists() {
                continue;
            }
            let output = std::process::Command::new(shell)
                .arg("-c")
                .arg(wrapped(command, Some("/")))
                .env("SHELL", shell)
                .output()
                .unwrap();
            let mut marker = Marker::default();
            let Seen::Done {
                leader,
                output: rest,
            } = marker.feed(&output.stdout)
            else {
                panic!("{shell}: expected the marker");
            };
            assert!(matches!(leader, Some(Leader::Group(_))), "{shell}");
            assert_eq!(String::from_utf8(rest).unwrap(), "it's|a\\b|\n", "{shell}");
        }
    }

    #[test]
    #[cfg(unix)]
    #[allow(clippy::disallowed_methods)] // A test running /bin/sh, not part of the daemon.
    fn a_wrapped_command_reports_its_pid_and_stops_when_the_folder_is_missing() {
        let run = |cwd| {
            std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(wrapped("echo ran; pwd", Some(cwd)))
                .env("SHELL", "/bin/sh")
                .output()
                .unwrap()
        };
        let output = run("/");
        let mut marker = Marker::default();
        let Seen::Done {
            leader,
            output: rest,
        } = marker.feed(&output.stdout)
        else {
            panic!("expected the marker");
        };
        assert!(leader.is_some());
        assert_eq!(String::from_utf8(rest).unwrap(), "ran\n/\n");
        let missing = run("/nonexistent/folder");
        assert_eq!(missing.status.code(), Some(1));
        assert!(!String::from_utf8_lossy(&missing.stdout).contains("ran"));
    }
}
