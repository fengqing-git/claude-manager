//! The command line: `session --dir <dir> --buttons hidden|default [--app claude|chrome]
//! [--stderr-fd <n>] [--plugin-dir <dir>] [--shell-prefix <path>]` or `open-url <link or path>`.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::app_spec::AppKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Buttons {
    /// This computer draws the window buttons (Mac): Linux hides its own.
    Hidden,
    Default,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Command {
    Session {
        dir: PathBuf,
        /// Claude Desktop when not given.
        app: AppKind,
        buttons: Buttons,
        /// The session's real stdin, stdout and stderr when the launcher pointed the standard
        /// ones elsewhere (the D-Bus daemon and the services it starts inherit those): they
        /// become this program's standard descriptors again.
        stdin_fd: Option<i32>,
        stdout_fd: Option<i32>,
        stderr_fd: Option<i32>,
        /// Claude Manager's plugin for Claude Desktop's Code tab.
        plugin_dir: Option<PathBuf>,
        /// The shell wrapper Claude Desktop's Code tab runs commands through.
        shell_prefix: Option<PathBuf>,
    },
    OpenUrl {
        url: String,
    },
}

/// Descriptors the launcher may hand over; 0–2 are stdio.
const STDIO_FDS: std::ops::RangeInclusive<i32> = 3..=255;

pub(crate) const USAGE: &str = "usage: cm-desktop-display session --dir <dir> --buttons hidden|default [--app claude|chrome] [--stdin-fd <n>] [--stdout-fd <n>] [--stderr-fd <n>] [--plugin-dir <dir>] [--shell-prefix <path>]\n       cm-desktop-display open-url <link or path>";

pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command, String> {
    let mut args = args.into_iter();
    let command = args.next().ok_or("missing command")?;
    match command.to_str() {
        Some("session") => parse_session(args),
        Some("open-url") => {
            let url = args.next().ok_or("missing url")?;
            if args.next().is_some() {
                return Err("open-url takes one url".into());
            }
            let url = url.into_string().map_err(|_| "the url is not UTF-8")?;
            Ok(Command::OpenUrl { url })
        }
        _ => Err("unknown command".into()),
    }
}

fn parse_session(mut args: impl Iterator<Item = OsString>) -> Result<Command, String> {
    let mut dir = None;
    let mut app = AppKind::default();
    let mut buttons = Buttons::Default;
    let mut stdin_fd = None;
    let mut stdout_fd = None;
    let mut stderr_fd = None;
    let mut plugin_dir = None;
    let mut shell_prefix = None;
    let absolute = |args: &mut dyn Iterator<Item = OsString>, flag: &str| {
        let value = PathBuf::from(args.next().ok_or(format!("{flag} needs a path"))?);
        if value.is_absolute() {
            Ok(value)
        } else {
            Err(format!("{flag} must be absolute"))
        }
    };
    while let Some(flag) = args.next() {
        match flag.to_str() {
            Some("--dir") => dir = Some(absolute(&mut args, "--dir")?),
            Some("--plugin-dir") => plugin_dir = Some(absolute(&mut args, "--plugin-dir")?),
            Some("--shell-prefix") => shell_prefix = Some(absolute(&mut args, "--shell-prefix")?),
            Some("--app") => {
                app = args
                    .next()
                    .and_then(|value| AppKind::from_name(value.to_str()?))
                    .ok_or("--app is claude or chrome")?;
            }
            Some("--buttons") => {
                buttons = match args.next().as_ref().and_then(|value| value.to_str()) {
                    Some("hidden") => Buttons::Hidden,
                    Some("default") => Buttons::Default,
                    _ => return Err("--buttons is hidden or default".into()),
                };
            }
            Some(flag @ ("--stdin-fd" | "--stdout-fd" | "--stderr-fd")) => {
                let fd = args
                    .next()
                    .and_then(|value| value.to_str()?.parse::<i32>().ok())
                    .filter(|fd| STDIO_FDS.contains(fd))
                    .ok_or(format!("{flag} needs a descriptor from 3 to 255"))?;
                match flag {
                    "--stdin-fd" => stdin_fd = Some(fd),
                    "--stdout-fd" => stdout_fd = Some(fd),
                    _ => stderr_fd = Some(fd),
                }
            }
            _ => return Err("unknown session flag".into()),
        }
    }
    if app == AppKind::Chrome && (plugin_dir.is_some() || shell_prefix.is_some()) {
        return Err("--plugin-dir and --shell-prefix are Claude Desktop's".into());
    }
    Ok(Command::Session {
        dir: dir.ok_or("session needs --dir")?,
        app,
        buttons,
        stdin_fd,
        stdout_fd,
        stderr_fd,
        plugin_dir,
        shell_prefix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> Result<Command, String> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn parses_a_session() {
        assert_eq!(
            parse_words(&[
                "session",
                "--dir",
                "/run/user/1000/x",
                "--buttons",
                "hidden"
            ]),
            Ok(Command::Session {
                dir: "/run/user/1000/x".into(),
                app: AppKind::Claude,
                buttons: Buttons::Hidden,
                stdin_fd: None,
                stdout_fd: None,
                stderr_fd: None,
                plugin_dir: None,
                shell_prefix: None,
            })
        );
    }

    #[test]
    fn takes_a_descriptor_for_diagnostics() {
        assert_eq!(
            parse_words(&[
                "session",
                "--dir",
                "/x",
                "--stderr-fd",
                "3",
                "--buttons",
                "default"
            ]),
            Ok(Command::Session {
                dir: "/x".into(),
                app: AppKind::Claude,
                buttons: Buttons::Default,
                stdin_fd: None,
                stdout_fd: None,
                stderr_fd: Some(3),
                plugin_dir: None,
                shell_prefix: None,
            })
        );
        assert!(parse_words(&["session", "--dir", "/x", "--stderr-fd", "2"]).is_err());
        assert!(matches!(
            parse_words(&[
                "session",
                "--dir",
                "/x",
                "--stdin-fd",
                "4",
                "--stdout-fd",
                "5"
            ]),
            Ok(Command::Session {
                stdin_fd: Some(4),
                stdout_fd: Some(5),
                stderr_fd: None,
                ..
            })
        ));
        assert!(parse_words(&["session", "--dir", "/x", "--stderr-fd", "x"]).is_err());
    }

    #[test]
    fn parses_open_url() {
        assert_eq!(
            parse_words(&["open-url", "https://claude.ai/"]),
            Ok(Command::OpenUrl {
                url: "https://claude.ai/".into()
            })
        );
    }

    #[test]
    fn takes_the_plugin_folder_and_shell_prefix() {
        assert_eq!(
            parse_words(&[
                "session",
                "--dir",
                "/x",
                "--plugin-dir",
                "/home/me/.cache/cm-desktop/plugin-1",
                "--shell-prefix",
                "/usr/local/libexec/cm/claude-shell",
            ]),
            Ok(Command::Session {
                dir: "/x".into(),
                app: AppKind::Claude,
                buttons: Buttons::Default,
                stdin_fd: None,
                stdout_fd: None,
                stderr_fd: None,
                plugin_dir: Some("/home/me/.cache/cm-desktop/plugin-1".into()),
                shell_prefix: Some("/usr/local/libexec/cm/claude-shell".into()),
            })
        );
        assert!(parse_words(&["session", "--dir", "/x", "--plugin-dir", "plugin"]).is_err());
        assert!(parse_words(&["session", "--dir", "/x", "--shell-prefix"]).is_err());
    }

    #[test]
    fn takes_the_app_as_its_launcher_passes_it() {
        assert_eq!(
            parse_words(&[
                "session",
                "--dir",
                "/run/user/1000/cm-chrome.x",
                "--app",
                "chrome",
                "--stderr-fd",
                "3",
                "--stdin-fd",
                "4",
                "--stdout-fd",
                "5",
                "--buttons",
                "hidden",
            ]),
            Ok(Command::Session {
                dir: "/run/user/1000/cm-chrome.x".into(),
                app: AppKind::Chrome,
                buttons: Buttons::Hidden,
                stdin_fd: Some(4),
                stdout_fd: Some(5),
                stderr_fd: Some(3),
                plugin_dir: None,
                shell_prefix: None,
            })
        );
        assert!(matches!(
            parse_words(&["session", "--dir", "/x", "--app", "claude"]),
            Ok(Command::Session {
                app: AppKind::Claude,
                ..
            })
        ));
        assert!(parse_words(&["session", "--dir", "/x", "--app", "firefox"]).is_err());
        assert!(parse_words(&["session", "--dir", "/x", "--app"]).is_err());
    }

    #[test]
    fn gives_google_chrome_nothing_of_the_code_tab() {
        for flag in ["--plugin-dir", "--shell-prefix"] {
            let words = ["session", "--dir", "/x", flag, "/y", "--app", "chrome"];
            assert!(parse_words(&words).is_err(), "{flag}");
        }
    }

    #[test]
    fn takes_whatever_follows_open_url_as_the_url() {
        assert_eq!(
            parse_words(&["open-url", "--help"]),
            Ok(Command::OpenUrl {
                url: "--help".into()
            })
        );
        assert!(parse_words(&["open-url", "https://a.example", "https://b.example"]).is_err());
    }

    #[test]
    fn rejects_a_relative_folder_and_unknown_flags() {
        assert!(parse_words(&["session", "--dir", "relative"]).is_err());
        assert!(parse_words(&["session", "--dir", "/x", "--force"]).is_err());
        assert!(parse_words(&["session", "--buttons", "hidden"]).is_err());
        assert!(parse_words(&["session", "--dir", "/x", "--buttons", "all"]).is_err());
        assert!(parse_words(&["format"]).is_err());
    }
}
