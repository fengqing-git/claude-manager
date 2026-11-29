//! What the terminal commands look like: the links on disk, and what a new login shell runs
//! for each name. Blocking: links are read and paths resolved.

use std::fs;
use std::path::Path;
use std::time::Duration;

use cm_model::{InstanceId, ManagerName, ShortcutPreferences};
use cm_platform::{
    CommandError, LinkStatus, LinkTarget, ProbeError, ShellEntry, ShellReport, command_path,
    is_command_file, link_status, probe, runs_program,
};
use cm_proto::{CommandStatus, LinkState, Resolution, ShellProblem, ShortcutStatus};

use crate::errors::Chain;

/// How long the login shell may take to start, the user's startup files included.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// A command name and the account it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Wanted {
    pub(super) name: String,
    pub(super) instance: Option<InstanceId>,
}

/// What the login shell said, or why it could not be asked.
pub(super) type Probe = Result<ShellReport, ShellProblem>;

/// Asks `shell` what it runs for each of `names`.
pub(super) fn ask_shell(shell: Option<&Path>, home: &Path, names: &[&str]) -> Probe {
    let Some(shell) = shell else {
        return Err(ShellProblem::Unsupported);
    };
    probe(shell, home, names, PROBE_TIMEOUT).map_err(|error| {
        tracing::info!(error = %Chain(&error), "could not ask the login shell about the commands");
        match error {
            ProbeError::Unsupported(_) => ShellProblem::Unsupported,
            ProbeError::Run(CommandError::TimedOut { .. }) => ShellProblem::TimedOut,
            ProbeError::InvalidName(_) | ProbeError::Run(_) | ProbeError::Incomplete => {
                ShellProblem::Failed
            }
        }
    })
}

/// The name for the manager command in `dir`. An install already in this folder keeps its
/// name; otherwise it is `cm`, unless something other than Claude Manager answers to that name.
pub(super) fn manager_name(
    kept: Option<&ShortcutPreferences>,
    dir: &Path,
    target: LinkTarget<'_>,
    probe: &Probe,
) -> ManagerName {
    if let Some(kept) = kept {
        return kept.name_for_cm;
    }
    let cm = ManagerName::Cm.as_str();
    let is_ours = |path: &Path| runs_program(path, target.program);
    let is_taken = match link_status(&command_path(dir, cm), target) {
        LinkStatus::Ours | LinkStatus::Stale => false,
        LinkStatus::Foreign => true,
        LinkStatus::Missing => match probe {
            Ok(report) => report.commands.get(cm).is_some_and(|entries| {
                entries.iter().any(|entry| match entry {
                    ShellEntry::File { path } => !is_ours(Path::new(path)),
                    _ => true,
                })
            }),
            // Without the shell's answer, the daemon's own PATH stands in.
            Err(_) => std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path).any(|entry| {
                    let candidate = command_path(&entry, cm);
                    candidate.is_file() && !is_ours(&candidate)
                })
            }),
        },
    };
    if is_taken {
        ManagerName::ClaudeManager
    } else {
        ManagerName::Cm
    }
}

/// Everything a status reports besides the commands themselves.
pub(super) struct Overview<'a> {
    pub(super) installed: Option<&'a ShortcutPreferences>,
    pub(super) dir: &'a Path,
    pub(super) manager: ManagerName,
    pub(super) shell: Option<&'a Path>,
    pub(super) target: LinkTarget<'a>,
}

pub(super) fn status(overview: &Overview<'_>, wanted: &[Wanted], probe: &Probe) -> ShortcutStatus {
    let report = probe.as_ref().ok();
    let commands = wanted
        .iter()
        .map(|wanted| {
            let link = link_state(link_status(
                &command_path(overview.dir, &wanted.name),
                overview.target,
            ));
            let entries = report.map(|report| {
                report
                    .commands
                    .get(&wanted.name)
                    .map_or(&[][..], Vec::as_slice)
            });
            CommandStatus {
                name: wanted.name.clone(),
                instance: wanted.instance,
                link,
                resolution: entries
                    .map(|entries| resolution(entries, overview.dir, &wanted.name, link)),
            }
        })
        .collect();
    ShortcutStatus {
        installed: overview.installed.is_some(),
        dir: overview.dir.display().to_string(),
        manager_name: overview.manager,
        shell: overview.shell.map(|shell| shell.display().to_string()),
        dir_on_path: report.map(|report| is_on_path(report, overview.dir)),
        shell_problem: probe.as_ref().err().copied(),
        rc_file: overview
            .installed
            .and_then(|installed| installed.rc_file.clone()),
        commands,
    }
}

pub(super) fn is_on_path(report: &ShellReport, dir: &Path) -> bool {
    report
        .path
        .iter()
        .any(|entry| same_dir(Path::new(entry), dir))
}

fn link_state(status: LinkStatus) -> LinkState {
    match status {
        LinkStatus::Missing => LinkState::Missing,
        LinkStatus::Ours => LinkState::Installed,
        LinkStatus::Stale => LinkState::Broken,
        LinkStatus::Foreign => LinkState::Conflict,
    }
}

/// What runs for `name`: its link only when the shell finds the link first and the link is
/// really Claude Manager's.
fn resolution(entries: &[ShellEntry], dir: &Path, name: &str, link: LinkState) -> Resolution {
    let Some(first) = entries.first() else {
        return Resolution::NotFound;
    };
    match first {
        ShellEntry::File { path } => {
            let found = Path::new(path);
            let is_link = is_command_file(found, name)
                && found.parent().is_some_and(|parent| same_dir(parent, dir));
            if is_link && link == LinkState::Installed {
                Resolution::Ours
            } else {
                Resolution::Program { path: path.clone() }
            }
        }
        ShellEntry::Alias { definition } => Resolution::Alias {
            definition: definition.clone(),
        },
        ShellEntry::Function { file } => Resolution::Function { file: file.clone() },
        ShellEntry::Builtin => Resolution::Builtin,
        ShellEntry::Keyword => Resolution::Keyword,
    }
}

/// Whether two paths name the same folder, also through symbolic links.
pub(super) fn same_dir(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::canonicalize(a), fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::collections::BTreeMap;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    #[cfg(unix)]
    use cm_platform::ShellKind;

    use super::*;

    #[cfg(unix)]
    fn report(path: &[&str], commands: &[(&str, Vec<ShellEntry>)]) -> ShellReport {
        ShellReport {
            kind: ShellKind::Zsh,
            path: path.iter().map(|entry| (*entry).to_owned()).collect(),
            config_dir: None,
            commands: commands
                .iter()
                .map(|(name, entries)| ((*name).to_owned(), entries.clone()))
                .collect::<BTreeMap<_, _>>(),
        }
    }

    fn file(path: &str) -> ShellEntry {
        ShellEntry::File {
            path: path.to_owned(),
        }
    }

    #[test]
    fn says_what_runs_for_each_name() {
        let dir = Path::new("/Users/a/.local/bin");
        let link = command_path(dir, "claude1");
        let link = link.to_str().unwrap();
        let installed = LinkState::Installed;
        let cases = [
            (vec![], installed, Resolution::NotFound),
            (vec![file(link)], installed, Resolution::Ours),
            (
                vec![file(link)],
                LinkState::Conflict,
                Resolution::Program { path: link.into() },
            ),
            (
                vec![file("/opt/old/claude1"), file(link)],
                installed,
                Resolution::Program {
                    path: "/opt/old/claude1".into(),
                },
            ),
            (
                vec![
                    ShellEntry::Alias {
                        definition: "ssh vm1 claude".into(),
                    },
                    file(link),
                ],
                installed,
                Resolution::Alias {
                    definition: "ssh vm1 claude".into(),
                },
            ),
            (
                vec![ShellEntry::Function {
                    file: Some("/Users/a/.zshrc".into()),
                }],
                installed,
                Resolution::Function {
                    file: Some("/Users/a/.zshrc".into()),
                },
            ),
            (vec![ShellEntry::Builtin], installed, Resolution::Builtin),
            (vec![ShellEntry::Keyword], installed, Resolution::Keyword),
        ];
        for (entries, link, expected) in cases {
            assert_eq!(resolution(&entries, dir, "claude1", link), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn finds_the_folder_on_path_through_links() {
        let home = tempfile::TempDir::new().unwrap();
        let dir = home.path().join(".local/bin");
        fs::create_dir_all(&dir).unwrap();
        let alias = home.path().join("bin");
        symlink(&dir, &alias).unwrap();
        let alias = alias.to_str().unwrap();
        assert!(is_on_path(&report(&["/usr/bin", alias], &[]), &dir));
        assert!(!is_on_path(&report(&["/usr/bin", "/bin"], &[]), &dir));
    }

    #[cfg(unix)]
    #[test]
    fn the_manager_keeps_its_name_or_steps_aside_for_another_cm() {
        let home = tempfile::TempDir::new().unwrap();
        let dir = home.path().join("bin");
        fs::create_dir(&dir).unwrap();
        let program = home.path().join("cm");
        fs::write(&program, "").unwrap();
        let target = LinkTarget {
            program: &program,
            previous: None,
        };
        let free: Probe = Ok(report(&[], &[("cm", vec![])]));
        let taken: Probe = Ok(report(&[], &[("cm", vec![file("/usr/local/bin/cm")])]));
        assert_eq!(manager_name(None, &dir, target, &free), ManagerName::Cm);
        assert_eq!(
            manager_name(None, &dir, target, &taken),
            ManagerName::ClaudeManager
        );
        let installed = ShortcutPreferences {
            dir: dir.display().to_string(),
            name_for_cm: ManagerName::Cm,
            rc_file: None,
            rc_file_created: false,
            program: None,
        };
        assert_eq!(
            manager_name(Some(&installed), &dir, target, &taken),
            ManagerName::Cm,
            "an installed name never changes"
        );

        // Claude Manager's own `cm` in the folder it is moving away from doesn't count.
        let old_dir = home.path().join("old-bin");
        fs::create_dir(&old_dir).unwrap();
        symlink(&program, old_dir.join("cm")).unwrap();
        let own: Probe = Ok(report(
            &[],
            &[("cm", vec![file(old_dir.join("cm").to_str().unwrap())])],
        ));
        assert_eq!(manager_name(None, &dir, target, &own), ManagerName::Cm);

        fs::write(dir.join("cm"), "another tool").unwrap();
        assert_eq!(
            manager_name(None, &dir, target, &free),
            ManagerName::ClaudeManager
        );
    }
}
