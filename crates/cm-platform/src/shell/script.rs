//! The script a probed shell runs. Names are written into it, so only plain command names are
//! accepted, and its output is framed by a marker that startup files cannot guess.

use std::collections::BTreeSet;

use uuid::Uuid;

use super::{ProbeError, ShellKind};

const MAX_NAMES: usize = 300;
const MAX_NAME_LEN: usize = 64;

/// The distinct `names`. Each must be 1–64 characters of `[A-Za-z0-9._-]` and not start with
/// `-`, so that it is safe inside single quotes and never read as an option.
pub(super) fn checked_names<'a>(names: &[&'a str]) -> Result<BTreeSet<&'a str>, ProbeError> {
    // Names past the limit cannot be asked about either.
    if let Some(&extra) = names.get(MAX_NAMES) {
        return Err(ProbeError::InvalidName(extra.to_owned()));
    }
    names
        .iter()
        .map(|&name| {
            if is_command_name(name) {
                Ok(name)
            } else {
                Err(ProbeError::InvalidName(name.to_owned()))
            }
        })
        .collect()
}

fn is_command_name(name: &str) -> bool {
    (1..=MAX_NAME_LEN).contains(&name.len())
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// `cm-probe-` and 32 random hex digits.
pub(super) fn new_marker() -> String {
    format!("cm-probe-{}", Uuid::new_v4().simple())
}

/// A script that prints `<marker> start`, `PATH=…`, and `CONFIG=…`, then for each name
/// `<marker> name <name>` followed by what `type -a` says about it, and finally
/// `<marker> end`. It prints an empty line first, in case startup files left a line unended.
pub(super) fn build(kind: ShellKind, marker: &str, names: &BTreeSet<&str>) -> String {
    let Dialect {
        print,
        path,
        config,
        type_all,
        guard,
    } = Dialect::of(kind);
    let mut lines = vec![format!("{print} '' '{marker} start' {path} {config}")];
    lines.extend(names.iter().map(|name| {
        format!("{print} '{marker} name {name}'; {type_all} '{name}' 2>/dev/null{guard}")
    }));
    lines.push(format!("{print} '{marker} end'"));
    lines.join("\n")
}

/// How each shell spells the script. Startup files cannot replace these commands: a leading
/// backslash skips aliases and `builtin` skips functions. Names are quoted so that zsh's
/// global aliases, which apply to any word, leave them alone.
struct Dialect {
    print: &'static str,
    path: &'static str,
    config: &'static str,
    type_all: &'static str,
    /// Keeps `set -e` in startup files from ending the script at the first unknown name.
    guard: &'static str,
}

impl Dialect {
    fn of(kind: ShellKind) -> Self {
        match kind {
            ShellKind::Zsh => Self {
                print: r"\builtin printf '%s\n'",
                path: r#""PATH=$PATH""#,
                config: r#""CONFIG=${ZDOTDIR:-$HOME}""#,
                type_all: r"\builtin type -a",
                guard: r" || \builtin true",
            },
            ShellKind::Bash => Self {
                print: r"\builtin printf '%s\n'",
                path: r#""PATH=$PATH""#,
                config: "'CONFIG='",
                type_all: r"\builtin type -a",
                guard: r" || \builtin true",
            },
            // fish has no aliases of its own, and joins a quoted path variable with colons.
            ShellKind::Fish => Self {
                print: r"builtin printf '%s\n'",
                path: r#""PATH=$PATH""#,
                config: r#""CONFIG=$__fish_config_dir""#,
                type_all: "builtin type -a",
                guard: "",
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_command_names() {
        let longest = "a".repeat(MAX_NAME_LEN);
        let names = [
            "claude",
            "claude-work",
            "a.b_c",
            "x86_64-gcc",
            "9",
            longest.as_str(),
        ];
        assert_eq!(checked_names(&names).unwrap().len(), names.len());
    }

    #[test]
    fn rejects_names_that_could_change_the_script() {
        let too_long = "a".repeat(MAX_NAME_LEN + 1);
        let names = [
            "",
            "-x",
            "--help",
            "a b",
            "$(x)",
            "`x`",
            "it's",
            "a;b",
            "a\nb",
            "a/b",
            "*",
            "ä",
            too_long.as_str(),
        ];
        for name in names {
            assert!(
                matches!(
                    checked_names(&["ok", name]),
                    Err(ProbeError::InvalidName(invalid)) if invalid == name
                ),
                "{name:?}"
            );
        }
    }

    #[test]
    fn asks_about_each_name_once() {
        let names = checked_names(&["b", "a", "b"]).unwrap();
        assert_eq!(names.into_iter().collect::<Vec<_>>(), ["a", "b"]);
    }

    #[test]
    fn limits_how_many_names_are_asked_about() {
        let owned: Vec<String> = (0..=MAX_NAMES)
            .map(|index| format!("name{index}"))
            .collect();
        let names: Vec<&str> = owned.iter().map(String::as_str).collect();
        assert_eq!(checked_names(&names[..MAX_NAMES]).unwrap().len(), MAX_NAMES);
        assert!(matches!(
            checked_names(&names),
            Err(ProbeError::InvalidName(name)) if name == "name300"
        ));
    }

    #[test]
    fn every_probe_gets_its_own_marker() {
        let marker = new_marker();
        let digits = marker.strip_prefix("cm-probe-").unwrap();
        assert_eq!(digits.len(), 32);
        assert!(digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
        assert_ne!(marker, new_marker());
    }

    #[test]
    fn zsh_script_bypasses_aliases_and_functions() {
        let names = BTreeSet::from(["claude", "cd"]);
        let expected = [
            r#"\builtin printf '%s\n' '' 'M start' "PATH=$PATH" "CONFIG=${ZDOTDIR:-$HOME}""#,
            r"\builtin printf '%s\n' 'M name cd'; \builtin type -a 'cd' 2>/dev/null || \builtin true",
            r"\builtin printf '%s\n' 'M name claude'; \builtin type -a 'claude' 2>/dev/null || \builtin true",
            r"\builtin printf '%s\n' 'M end'",
        ];
        assert_eq!(build(ShellKind::Zsh, "M", &names), expected.join("\n"));
    }

    #[test]
    fn bash_script_has_no_config_folder() {
        let names = BTreeSet::from(["claude"]);
        let expected = [
            r#"\builtin printf '%s\n' '' 'M start' "PATH=$PATH" 'CONFIG='"#,
            r"\builtin printf '%s\n' 'M name claude'; \builtin type -a 'claude' 2>/dev/null || \builtin true",
            r"\builtin printf '%s\n' 'M end'",
        ];
        assert_eq!(build(ShellKind::Bash, "M", &names), expected.join("\n"));
    }

    #[test]
    fn fish_script_uses_fish_syntax() {
        let names = BTreeSet::from(["claude"]);
        let expected = [
            r#"builtin printf '%s\n' '' 'M start' "PATH=$PATH" "CONFIG=$__fish_config_dir""#,
            r"builtin printf '%s\n' 'M name claude'; builtin type -a 'claude' 2>/dev/null",
            r"builtin printf '%s\n' 'M end'",
        ];
        assert_eq!(build(ShellKind::Fish, "M", &names), expected.join("\n"));
    }
}
