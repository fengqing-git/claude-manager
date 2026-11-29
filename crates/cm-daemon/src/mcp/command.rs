//! Finding the program a server's `command` names, the way a shell on this computer would,
//! but never in the working folder unless the command says so. Plain text handling, so the
//! Windows rules are tested on every platform.

use std::path::{Path, PathBuf};

/// What Windows searches when `PATHEXT` names nothing usable.
const DEFAULT_EXTENSIONS: &str = ".COM;.EXE;.BAT;.CMD";

/// Unix: a command with a `/` is a path (relative to `cwd`); otherwise the first runnable
/// file named so in a `PATH` folder. Empty `PATH` entries, which would mean the working
/// folder, are skipped.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn resolve_unix(
    command: &str,
    cwd: &Path,
    path: Option<&str>,
    is_runnable: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    if command.contains('/') {
        let candidate = cwd.join(command);
        return is_runnable(&candidate).then_some(candidate);
    }
    path?
        .split(':')
        .filter(|dir| dir.starts_with('/'))
        .map(|dir| Path::new(dir).join(command))
        .find(|candidate| is_runnable(candidate))
}

/// Windows: a command with a separator or drive is a path (relative to `cwd`); otherwise it
/// is looked up in the `PATH` folders. Either way, without one of the `PATHEXT` extensions
/// each is tried in turn, as Command Prompt does.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn resolve_windows(
    command: &str,
    cwd: &str,
    path: Option<&str>,
    pathext: Option<&str>,
    is_file: impl Fn(&str) -> bool,
) -> Option<String> {
    let extensions = extensions(pathext);
    let has_known_extension = command.rfind('.').is_some_and(|dot| {
        let extension = command[dot..].to_ascii_lowercase();
        !extension.contains(['\\', '/']) && extensions.contains(&extension)
    });
    let candidates = |base: String| -> Vec<String> {
        let mut all = Vec::new();
        if has_known_extension {
            all.push(base.clone());
        }
        all.extend(
            extensions
                .iter()
                .map(|extension| format!("{base}{extension}")),
        );
        all
    };
    let is_path = command.contains(['\\', '/']) || command.as_bytes().get(1) == Some(&b':');
    if is_path {
        let command = command.replace('/', "\\");
        let base = if is_absolute_windows(&command) {
            command
        } else {
            format!("{}\\{command}", cwd.trim_end_matches('\\'))
        };
        return candidates(base)
            .into_iter()
            .find(|candidate| is_file(candidate));
    }
    path?
        .split(';')
        .map(|dir| dir.trim().trim_matches('"'))
        .filter(|dir| is_absolute_windows(dir))
        .map(|dir| dir.trim_end_matches(['\\', '/']))
        .flat_map(|dir| candidates(format!("{dir}\\{command}")))
        .find(|candidate| is_file(candidate))
}

fn is_absolute_windows(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with("\\\\")
        || (bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && matches!(bytes[2], b'\\' | b'/'))
}

fn extensions(value: Option<&str>) -> Vec<String> {
    let parse = |value: &str| -> Vec<String> {
        value
            .split(';')
            .map(str::trim)
            .filter(|extension| {
                extension.len() > 1
                    && extension.starts_with('.')
                    && !extension[1..].contains(['.', '\\', '/', ':', '*', '?', '"'])
            })
            .map(str::to_ascii_lowercase)
            .collect()
    };
    let found = parse(value.unwrap_or_default());
    if found.is_empty() {
        parse(DEFAULT_EXTENSIONS)
    } else {
        found
    }
}

/// `cmd /e:on /v:off /d /s /c` needs one outer quote pair and batch escaping, rather than
/// the CRT argument rules. This follows Rust's standard-library batch argument encoding.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn windows_batch_line(program: &str, args: &[String]) -> Result<String, &'static str> {
    if program.is_empty() || program.contains(['\0', '\r', '\n', '"']) || program.ends_with('\\') {
        return Err("the batch program path is invalid");
    }
    if args.iter().any(|arg| arg.contains(['\0', '\r', '\n'])) {
        return Err("batch arguments cannot contain NUL or line breaks");
    }
    let mut line = String::from("\"");
    for (index, value) in std::iter::once(program)
        .chain(args.iter().map(String::as_str))
        .enumerate()
    {
        if index > 0 {
            line.push(' ');
        }
        line.push('"');
        let mut backslashes = 0;
        for character in value.chars() {
            if character == '\\' {
                backslashes += 1;
            } else {
                if character == '"' {
                    line.extend(std::iter::repeat_n('\\', backslashes));
                    line.push('"');
                } else if character == '%' {
                    line.push_str("%%cd:~,");
                }
                backslashes = 0;
            }
            line.push(character);
        }
        line.extend(std::iter::repeat_n('\\', backslashes));
        line.push('"');
    }
    line.push('"');
    Ok(line)
}

/// Whether the file can be run: a regular file with an execute bit (Unix) or any file
/// (Windows, where the extension decides).
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn is_runnable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_commands_are_found_in_path_but_never_in_the_working_folder() {
        let files = ["/opt/homebrew/bin/npx", "/usr/bin/env", "/work/tool"];
        let exists = |path: &Path| files.iter().any(|file| Path::new(file) == path);
        let find = |command: &str, path: Option<&str>| {
            resolve_unix(command, Path::new("/work"), path, exists)
        };
        let path = Some("/usr/bin::/opt/homebrew/bin:relative");
        assert_eq!(
            find("npx", path),
            Some(PathBuf::from("/opt/homebrew/bin/npx"))
        );
        assert_eq!(find("env", path), Some(PathBuf::from("/usr/bin/env")));
        assert_eq!(find("tool", path), None);
        assert_eq!(find("./tool", path), Some(PathBuf::from("/work/./tool")));
        assert_eq!(
            find("/usr/bin/env", None),
            Some(PathBuf::from("/usr/bin/env"))
        );
        assert_eq!(find("npx", None), None);
    }

    #[test]
    fn windows_commands_get_their_extensions() {
        let files = [
            r"C:\Program Files\nodejs\npx.cmd",
            r"C:\Program Files\nodejs\node.exe",
            r"C:\Users\Alice\bin\server.bat",
            r"C:\Users\Alice\proj\tools\run.exe",
            r"C:\Tools\uvx.EXE",
        ];
        let exists = |path: &str| files.iter().any(|file| file.eq_ignore_ascii_case(path));
        let path = Some(r#"C:\Windows\system32;"C:\Program Files\nodejs\";relative;C:\Tools"#);
        let find = |command: &str| {
            resolve_windows(
                command,
                r"C:\Users\Alice\proj",
                path,
                Some(".COM;.EXE;.BAT;.CMD"),
                exists,
            )
        };
        assert_eq!(
            find("npx").as_deref(),
            Some(r"C:\Program Files\nodejs\npx.cmd")
        );
        assert_eq!(
            find("node.exe").as_deref(),
            Some(r"C:\Program Files\nodejs\node.exe")
        );
        assert_eq!(find("uvx").as_deref(), Some(r"C:\Tools\uvx.exe"));
        assert_eq!(
            find(r"tools\run").as_deref(),
            Some(r"C:\Users\Alice\proj\tools\run.exe")
        );
        assert_eq!(
            find("C:/Users/Alice/bin/server").as_deref(),
            Some(r"C:\Users\Alice\bin\server.bat")
        );
        assert_eq!(find("server"), None);
        assert_eq!(find("missing"), None);
    }

    #[test]
    fn windows_extensions_fall_back_to_the_defaults() {
        assert_eq!(extensions(None), [".com", ".exe", ".bat", ".cmd"]);
        assert_eq!(
            extensions(Some(";;bad;.*")),
            [".com", ".exe", ".bat", ".cmd"]
        );
        assert_eq!(extensions(Some(".PY;.EXE")), [".py", ".exe"]);
    }

    #[test]
    fn windows_search_skips_drive_relative_path_entries() {
        let result = resolve_windows("tool", r"C:\work", Some("C:;relative;;"), None, |_| true);
        assert_eq!(result, None);
        assert_eq!(
            resolve_windows("tool", r"C:\work", Some("C:\\"), None, |_| true),
            Some(r"C:\tool.com".to_owned())
        );
    }

    #[test]
    fn windows_batch_arguments_keep_shell_operators_and_expansions_inside_quotes() {
        let args = [
            "-y",
            "a & b|c>d<e^(f)",
            "%TOKEN%",
            "!TOKEN!",
            "a\"&whoami",
            "C:\\a b\\",
            "",
        ]
        .map(str::to_owned);
        assert_eq!(
            windows_batch_line(r"C:\Program Files\nodejs\npx.cmd", &args).unwrap(),
            concat!(
                "\"\"C:\\Program Files\\nodejs\\npx.cmd\" \"-y\" ",
                "\"a & b|c>d<e^(f)\" \"%%cd:~,%TOKEN%%cd:~,%\" ",
                "\"!TOKEN!\" \"a\"\"&whoami\" \"C:\\a b\\\\\" \"\"\""
            )
        );
        for invalid in ["a\nb", "a\rb", "a\0b"] {
            assert!(windows_batch_line(r"C:\x.cmd", &[invalid.into()]).is_err());
        }
        assert!(windows_batch_line("a\"&whoami.cmd", &[]).is_err());
        assert!(windows_batch_line("C:\\folder\\", &[]).is_err());
    }
}
