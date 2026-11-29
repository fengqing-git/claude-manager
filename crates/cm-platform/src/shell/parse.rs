//! Reading what the probe script printed. Only the lines between its start and end markers
//! count; startup files may print anything before them, and logout files after them.

use std::collections::BTreeSet;

use super::phrases::{self, truncated};
use super::{ProbeError, ShellKind, ShellReport};

/// The report in `stdout`, which must answer each of `names` exactly once.
pub(super) fn report(
    kind: ShellKind,
    marker: &str,
    names: &BTreeSet<&str>,
    stdout: &str,
) -> Result<ShellReport, ProbeError> {
    let body = framed(stdout, marker).ok_or(ProbeError::Incomplete)?;
    let name_line = format!("{marker} name ");
    let mut header = Vec::new();
    let mut answers: Vec<(&str, Vec<&str>)> = Vec::new();
    for line in body {
        if let Some(name) = line.strip_prefix(&name_line) {
            answers.push((name, Vec::new()));
        } else if let Some((_, lines)) = answers.last_mut() {
            lines.push(line);
        } else {
            header.push(line);
        }
    }
    let answered: BTreeSet<&str> = answers.iter().map(|(name, _)| *name).collect();
    if answered != *names || answers.len() != names.len() {
        return Err(ProbeError::Incomplete);
    }
    let value = |key: &str| {
        header
            .iter()
            .find_map(|line| line.strip_prefix(key))
            .ok_or(ProbeError::Incomplete)
    };
    let path = value("PATH=")?;
    let config = value("CONFIG=")?;
    Ok(ShellReport {
        kind,
        path: path
            .split(':')
            .filter(|entry| !entry.is_empty())
            .map(truncated)
            .collect(),
        config_dir: (!config.is_empty()).then(|| truncated(config)),
        commands: answers
            .into_iter()
            .map(|(name, lines)| (name.to_owned(), phrases::entries(kind, name, &lines)))
            .collect(),
    })
}

/// The lines after `<marker> start` up to `<marker> end`, or `None` without both.
fn framed<'a>(stdout: &'a str, marker: &str) -> Option<Vec<&'a str>> {
    let start = format!("{marker} start");
    let end = format!("{marker} end");
    let mut lines = stdout.lines();
    lines.find(|line| *line == start)?;
    let mut body = Vec::new();
    for line in lines {
        if line == end {
            return Some(body);
        }
        body.push(line);
    }
    None
}

/// The NUL-terminated `NAME=value` entries between both markers. Truncated output never
/// produces a partial environment; startup and logout noise is left out.
pub(super) fn environment(stdout: &[u8], marker: &[u8]) -> Option<Vec<(String, String)>> {
    let start_marker = [marker, b" start\0"].concat();
    let end_marker = [marker, b" end\0"].concat();
    let start = stdout
        .windows(start_marker.len())
        .position(|window| window == start_marker)?
        + start_marker.len();
    let rest = &stdout[start..];
    let end = rest
        .windows(end_marker.len())
        .position(|window| window == end_marker)?;
    let body = &rest[..end];
    if body.last() != Some(&0) {
        return None;
    }
    let variables: Vec<(String, String)> = body
        .split(|byte| *byte == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok())
        .filter_map(|entry| entry.split_once('='))
        .filter(|(name, _)| !name.is_empty())
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect();
    (!variables.is_empty()).then_some(variables)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::shell::ShellEntry;

    const MARKER: &str = "cm-probe-test";

    fn read(kind: ShellKind, names: &[&str], stdout: &[&str]) -> Result<ShellReport, ProbeError> {
        report(
            kind,
            MARKER,
            &names.iter().copied().collect(),
            &stdout.join("\n"),
        )
    }

    fn file_at(path: &str) -> ShellEntry {
        ShellEntry::File {
            path: path.to_owned(),
        }
    }

    fn commands(answers: &[(&str, &[ShellEntry])]) -> BTreeMap<String, Vec<ShellEntry>> {
        answers
            .iter()
            .map(|(name, entries)| ((*name).to_owned(), entries.to_vec()))
            .collect()
    }

    #[test]
    fn reads_a_bash_answer_between_startup_and_logout_noise() {
        let stdout = [
            "noise from .bash_profile",
            "",
            "cm-probe-test start",
            "PATH=/h/first:/h/.local/bin::/usr/bin:",
            "CONFIG=",
            "cm-probe-test name claude1",
            "claude1 is /h/.local/bin/claude1",
            "cm-probe-test name claude2",
            "claude2 is aliased to `echo old tool'",
            "cm-probe-test name claude3",
            "claude3 is a function",
            "claude3 () ",
            "{ ",
            "    echo f",
            "}",
            "cm-probe-test name claude4",
            "claude4 is /h/first/claude4",
            "claude4 is /h/.local/bin/claude4",
            "cm-probe-test name claude9",
            "cm-probe-test name if",
            "if is a shell keyword",
            "cm-probe-test end",
            "noise from .bash_logout",
        ];
        let names = ["claude1", "claude2", "claude3", "claude4", "claude9", "if"];
        let expected = ShellReport {
            kind: ShellKind::Bash,
            path: vec!["/h/first".into(), "/h/.local/bin".into(), "/usr/bin".into()],
            config_dir: None,
            commands: commands(&[
                ("claude1", &[file_at("/h/.local/bin/claude1")]),
                (
                    "claude2",
                    &[ShellEntry::Alias {
                        definition: "echo old tool".into(),
                    }],
                ),
                ("claude3", &[ShellEntry::Function { file: None }]),
                (
                    "claude4",
                    &[
                        file_at("/h/first/claude4"),
                        file_at("/h/.local/bin/claude4"),
                    ],
                ),
                ("claude9", &[]),
                ("if", &[ShellEntry::Keyword]),
            ]),
        };
        assert_eq!(read(ShellKind::Bash, &names, &stdout).unwrap(), expected);
    }

    #[test]
    fn reads_a_zsh_answer_after_an_unended_line() {
        let stdout = [
            "noise without a newline",
            "cm-probe-test start",
            "PATH=/h/my tools:/usr/bin",
            "CONFIG=/h/.config/zsh",
            "cm-probe-test name cd",
            "cd is a shell builtin",
            "cd is /usr/bin/cd",
            "cm-probe-test name claude2",
            "claude2 is an alias for echo old tool",
            "claude2 is an autoload shell function",
            "cm-probe-test name claude3",
            "claude3 is a shell function from /h/.zshrc",
            "cm-probe-test name claude5",
            "claude5 is '/h/my tools/claude5'",
            "claude5 is /usr/bin/claude5",
            "cm-probe-test name claude9",
            "claude9 not found",
            "cm-probe-test name if",
            "if is a reserved word",
            "cm-probe-test end",
        ];
        let names = ["cd", "claude2", "claude3", "claude5", "claude9", "if"];
        let expected = ShellReport {
            kind: ShellKind::Zsh,
            path: vec!["/h/my tools".into(), "/usr/bin".into()],
            config_dir: Some("/h/.config/zsh".into()),
            commands: commands(&[
                ("cd", &[ShellEntry::Builtin, file_at("/usr/bin/cd")]),
                (
                    "claude2",
                    &[
                        ShellEntry::Alias {
                            definition: "echo old tool".into(),
                        },
                        ShellEntry::Function { file: None },
                    ],
                ),
                (
                    "claude3",
                    &[ShellEntry::Function {
                        file: Some("/h/.zshrc".into()),
                    }],
                ),
                (
                    "claude5",
                    &[file_at("/h/my tools/claude5"), file_at("/usr/bin/claude5")],
                ),
                ("claude9", &[]),
                ("if", &[ShellEntry::Keyword]),
            ]),
        };
        assert_eq!(read(ShellKind::Zsh, &names, &stdout).unwrap(), expected);
    }

    #[test]
    fn reads_a_fish_answer() {
        let stdout = [
            "",
            "cm-probe-test start",
            "PATH=/h/.local/bin:/usr/bin",
            "CONFIG=/h/.config/fish",
            "cm-probe-test name cd",
            "cd is a function with definition",
            "# Defined in /opt/homebrew/share/fish/functions/cd.fish @ line 4",
            "function cd --description 'Change directory'",
            "    builtin cd $argv",
            "end",
            "cd is a builtin",
            "cm-probe-test name claude2",
            "claude2 is a function with definition",
            "# Defined via `source`",
            "function claude2 --wraps='echo old tool' --description 'alias claude2=echo old tool'",
            "  echo old tool $argv",
            "end",
            "cm-probe-test name claude4",
            "claude4 is /h/first/claude4",
            "claude4 is /h/.local/bin/claude4",
            "cm-probe-test name claude9",
            "cm-probe-test end",
        ];
        let names = ["cd", "claude2", "claude4", "claude9"];
        let report = read(ShellKind::Fish, &names, &stdout).unwrap();
        assert_eq!(report.config_dir.as_deref(), Some("/h/.config/fish"));
        assert_eq!(
            report.commands,
            commands(&[
                (
                    "cd",
                    &[
                        ShellEntry::Function {
                            file: Some("/opt/homebrew/share/fish/functions/cd.fish".into()),
                        },
                        ShellEntry::Builtin,
                    ],
                ),
                ("claude2", &[ShellEntry::Function { file: None }]),
                (
                    "claude4",
                    &[
                        file_at("/h/first/claude4"),
                        file_at("/h/.local/bin/claude4"),
                    ],
                ),
                ("claude9", &[]),
            ])
        );
    }

    #[test]
    fn an_answer_without_its_end_marker_is_incomplete() {
        let stdout = [
            "cm-probe-test start",
            "PATH=/usr/bin",
            "CONFIG=",
            "cm-probe-test name claude",
            "claude is /usr/bin/claude",
        ];
        assert!(matches!(
            read(ShellKind::Bash, &["claude"], &stdout),
            Err(ProbeError::Incomplete)
        ));
    }

    #[test]
    fn an_answer_without_its_start_marker_is_incomplete() {
        let stdout = [
            "PATH=/usr/bin",
            "CONFIG=",
            "cm-probe-test name claude",
            "cm-probe-test end",
        ];
        assert!(matches!(
            read(ShellKind::Bash, &["claude"], &stdout),
            Err(ProbeError::Incomplete)
        ));
    }

    #[test]
    fn markers_of_another_probe_do_not_count() {
        let stdout = [
            "cm-probe-other start",
            "PATH=/usr/bin",
            "CONFIG=",
            "cm-probe-other name claude",
            "cm-probe-other end",
        ];
        assert!(matches!(
            read(ShellKind::Bash, &["claude"], &stdout),
            Err(ProbeError::Incomplete)
        ));
    }

    #[test]
    fn an_answer_that_skips_or_adds_a_name_is_incomplete() {
        let answers: [&[&str]; 3] = [
            &["cm-probe-test name a"],
            &["cm-probe-test name a", "cm-probe-test name c"],
            &[
                "cm-probe-test name a",
                "cm-probe-test name b",
                "cm-probe-test name b",
            ],
        ];
        for answer in answers {
            let stdout = [
                &["cm-probe-test start", "PATH=/usr/bin", "CONFIG="],
                answer,
                &["cm-probe-test end"],
            ]
            .concat();
            assert!(
                matches!(
                    read(ShellKind::Bash, &["a", "b"], &stdout),
                    Err(ProbeError::Incomplete)
                ),
                "{answer:?}"
            );
        }
    }

    #[test]
    fn an_answer_without_path_or_config_is_incomplete() {
        for header in ["PATH=/usr/bin", "CONFIG="] {
            let stdout = [
                "cm-probe-test start",
                header,
                "cm-probe-test name claude",
                "cm-probe-test end",
            ];
            assert!(
                matches!(
                    read(ShellKind::Zsh, &["claude"], &stdout),
                    Err(ProbeError::Incomplete)
                ),
                "{header:?}"
            );
        }
    }

    #[test]
    fn reads_the_environment_after_the_marker_without_logout_noise() {
        let stdout = b"motd\nMARK start\0PATH=/usr/bin:/opt/bin\0TOKEN=a=b\0bad\0\xff=x\0EMPTY=\0MARK end\0FAKE=logout\0bye\n";
        let variables = environment(stdout, b"MARK").unwrap();
        assert_eq!(
            variables,
            [
                ("PATH".to_owned(), "/usr/bin:/opt/bin".to_owned()),
                ("TOKEN".to_owned(), "a=b".to_owned()),
                ("EMPTY".to_owned(), String::new()),
            ]
        );
        assert_eq!(environment(b"PATH=/bin\0", b"MARK"), None);
        assert_eq!(environment(b"MARKunterminated", b"MARK"), None);
        assert_eq!(environment(b"MARK start\0PATH=/bin\0", b"MARK"), None);
        assert_eq!(
            environment(b"MARK start\0PATH=/binMARK end\0", b"MARK"),
            None
        );
        assert_eq!(environment(b"MARK start\0MARK end\0", b"MARK"), None);
    }
}
