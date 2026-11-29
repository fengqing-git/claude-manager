//! The terminal commands: installed, on `PATH`, and not hidden behind anything else. Pure,
//! like [`super::checks`].

use std::path::Path;

use cm_proto::{
    Check, CheckId, CheckOutcome, CheckStatus, CommandStatus, LinkState, ShortcutStatus,
};

use crate::shortcuts::tilde;

/// The command fixes are spelled with: the installed manager command, else plain `cm`.
fn manager(status: &ShortcutStatus) -> &'static str {
    if status.installed {
        status.manager_name.as_str()
    } else {
        "cm"
    }
}

/// Installed, linked, and not hidden behind anything else. The most pressing problem wins.
pub(super) fn shortcuts(status: &ShortcutStatus, home: &Path) -> Check {
    let check = |status, outcome| Check::new(CheckId::Shortcuts, status, outcome);
    let dir = tilde(Path::new(&status.dir), home);
    let manager = manager(status);
    if !status.installed {
        return check(CheckStatus::Warning, CheckOutcome::NotInstalled)
            .with_fix(format!("{manager} shortcuts install"));
    }
    let names = |keep: &dyn Fn(&CommandStatus) -> bool| {
        status
            .commands
            .iter()
            .filter(|command| keep(command))
            .map(|command| command.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let conflicts = names(&|command| command.link == LinkState::Conflict);
    if !conflicts.is_empty() {
        return check(CheckStatus::Warning, CheckOutcome::Conflict)
            .with_param("dir", dir)
            .with_param("commands", conflicts);
    }
    let broken = names(&|command| command.link != LinkState::Installed);
    if !broken.is_empty() {
        return check(CheckStatus::Warning, CheckOutcome::Broken)
            .with_param("commands", broken)
            .with_fix(format!("{manager} shortcuts install"));
    }
    let shadowed = names(&|command| {
        command
            .resolution
            .as_ref()
            .is_some_and(|resolution| resolution.is_shadowed())
    });
    if !shadowed.is_empty() {
        return check(CheckStatus::Warning, CheckOutcome::Shadowed)
            .with_param("commands", shadowed)
            .with_fix(format!("{manager} shortcuts status"));
    }
    check(CheckStatus::Ok, CheckOutcome::Ok).with_param("dir", dir)
}

pub(super) fn shortcuts_path(status: &ShortcutStatus, home: &Path) -> Check {
    let check = |status, outcome| Check::new(CheckId::ShortcutsPath, status, outcome);
    let dir = tilde(Path::new(&status.dir), home);
    match status.dir_on_path {
        Some(true) => check(CheckStatus::Ok, CheckOutcome::Ok).with_param("dir", dir),
        Some(false) => check(CheckStatus::Warning, CheckOutcome::NotOnPath)
            .with_param("dir", dir)
            .with_fix(format!(
                "{} shortcuts install --add-to-path",
                manager(status)
            )),
        None => check(CheckStatus::Info, CheckOutcome::Unknown)
            .with_param("shell", status.shell.as_deref().unwrap_or("?")),
    }
}

/// When the commands' status could not be read at all.
pub(super) fn unknown() -> [Check; 2] {
    [
        Check::new(
            CheckId::Shortcuts,
            CheckStatus::Warning,
            CheckOutcome::Unknown,
        ),
        Check::new(
            CheckId::ShortcutsPath,
            CheckStatus::Info,
            CheckOutcome::Unknown,
        )
        .with_param("shell", "?"),
    ]
}

#[cfg(test)]
mod tests {
    use cm_model::{InstanceId, ManagerName};
    use cm_proto::{Resolution, ShellProblem};

    use super::*;

    const HOME: &str = "/Users/a";

    fn outcome(check: &Check) -> (CheckStatus, CheckOutcome) {
        assert!(
            check.id.outcomes().contains(&check.outcome),
            "{} can't be {}",
            check.id,
            check.outcome
        );
        (check.status, check.outcome)
    }

    fn shortcut_status(
        installed: bool,
        dir_on_path: Option<bool>,
        commands: Vec<CommandStatus>,
    ) -> ShortcutStatus {
        ShortcutStatus {
            installed,
            dir: "/Users/a/.local/bin".into(),
            manager_name: ManagerName::Cm,
            shell: Some("/bin/zsh".into()),
            dir_on_path,
            shell_problem: dir_on_path.is_none().then_some(ShellProblem::TimedOut),
            rc_file: None,
            commands,
        }
    }

    fn command(name: &str, link: LinkState, resolution: Resolution) -> CommandStatus {
        CommandStatus {
            name: name.into(),
            instance: (name != "cm").then(InstanceId::generate),
            link,
            resolution: Some(resolution),
        }
    }

    #[test]
    fn shortcuts_report_their_most_pressing_problem() {
        let home = Path::new(HOME);
        let ok = || command("cm", LinkState::Installed, Resolution::Ours);
        let cases = [
            (
                shortcut_status(false, Some(false), vec![]),
                CheckOutcome::NotInstalled,
            ),
            (
                shortcut_status(
                    true,
                    Some(true),
                    vec![
                        ok(),
                        command("claude1", LinkState::Conflict, Resolution::NotFound),
                    ],
                ),
                CheckOutcome::Conflict,
            ),
            (
                shortcut_status(
                    true,
                    Some(true),
                    vec![
                        ok(),
                        command("claude1", LinkState::Broken, Resolution::NotFound),
                    ],
                ),
                CheckOutcome::Broken,
            ),
            (
                shortcut_status(
                    true,
                    Some(true),
                    vec![
                        ok(),
                        command(
                            "claude1",
                            LinkState::Installed,
                            Resolution::Alias {
                                definition: "x".into(),
                            },
                        ),
                    ],
                ),
                CheckOutcome::Shadowed,
            ),
            (
                shortcut_status(true, Some(true), vec![ok()]),
                CheckOutcome::Ok,
            ),
        ];
        for (status, expected) in cases {
            let check = shortcuts(&status, home);
            assert_eq!(outcome(&check).1, expected);
        }
        let check = shortcuts(&shortcut_status(true, Some(true), vec![ok()]), home);
        #[cfg(unix)]
        assert_eq!(check.params["dir"], "~/.local/bin");
        #[cfg(windows)]
        assert_eq!(check.params["dir"], "/Users/a/.local/bin");
    }

    #[test]
    fn fixes_name_the_installed_manager_command() {
        let home = Path::new(HOME);
        let mut status = shortcut_status(
            true,
            Some(false),
            vec![command("claude1", LinkState::Broken, Resolution::NotFound)],
        );
        status.manager_name = ManagerName::ClaudeManager;
        assert_eq!(
            shortcuts(&status, home).fix.as_deref(),
            Some("claude-manager shortcuts install")
        );
        assert_eq!(
            shortcuts_path(&status, home).fix.as_deref(),
            Some("claude-manager shortcuts install --add-to-path")
        );
        for check in unknown() {
            assert_eq!(outcome(&check).1, CheckOutcome::Unknown);
        }
    }

    #[test]
    fn the_path_check_follows_the_shell() {
        let home = Path::new(HOME);
        assert_eq!(
            outcome(&shortcuts_path(
                &shortcut_status(true, Some(true), vec![]),
                home
            ))
            .0,
            CheckStatus::Ok
        );
        let missing = shortcuts_path(&shortcut_status(true, Some(false), vec![]), home);
        assert_eq!(
            outcome(&missing),
            (CheckStatus::Warning, CheckOutcome::NotOnPath)
        );
        assert_eq!(
            missing.fix.as_deref(),
            Some("cm shortcuts install --add-to-path")
        );
        let unknown = shortcuts_path(&shortcut_status(true, None, vec![]), home);
        assert_eq!(
            outcome(&unknown),
            (CheckStatus::Info, CheckOutcome::Unknown)
        );
        assert_eq!(unknown.params["shell"], "/bin/zsh");
    }
}
