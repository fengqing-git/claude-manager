//! `cm shortcuts`: the terminal commands, and whether a new terminal finds them.

use std::path::{Component, Path, PathBuf};

use cm_model::ManagerName;
use cm_proto::method;
use cm_proto::{
    ApiError, CommandStatus, InstallShortcuts, LinkState, Resolution, ShellProblem, ShortcutStatus,
};
use unicode_width::UnicodeWidthStr;

use crate::app::{App, Failure, invoked_manager_name};
use crate::cli::ShortcutsCommand;
use crate::i18n::Texts;
use crate::output::{BAD, DIM, GOOD, WARN, home_relative};

pub(crate) async fn run(app: &mut App, command: ShortcutsCommand) -> Result<i32, Failure> {
    match command {
        ShortcutsCommand::Status { json } => {
            let status = app.call::<method::ShortcutsStatus>(()).await?;
            if json {
                print_json(&status)?;
            } else {
                print_status(app.texts(), &status);
            }
            Ok(0)
        }
        ShortcutsCommand::Install { dir, add_to_path } => install(app, dir, add_to_path).await,
        ShortcutsCommand::Uninstall => {
            let installed = app.call::<method::PrefsGet>(()).await?.shortcuts;
            app.call::<method::ShortcutsUninstall>(()).await?;
            let texts = app.texts();
            match installed {
                Some(installed) => println!(
                    "{}",
                    texts.format(
                        "shortcuts.uninstalled",
                        &[("dir", &home_relative(&installed.dir))]
                    )
                ),
                None => println!("{}", texts.get("shortcuts.nothing_installed")),
            }
            Ok(0)
        }
    }
}

async fn install(app: &mut App, dir: Option<PathBuf>, add_to_path: bool) -> Result<i32, Failure> {
    let dir = match dir {
        Some(dir) if dir.is_relative() => {
            let cwd = std::env::current_dir()
                .map_err(|error| Failure::Api(ApiError::invalid_request(error.to_string())))?;
            Some(lexically_normal(&cwd.join(dir)))
        }
        Some(dir) => Some(lexically_normal(&dir)),
        None => None,
    };
    let status = app
        .call::<method::ShortcutsInstall>(InstallShortcuts {
            dir: dir.map(|dir| dir.to_string_lossy().into_owned()),
            add_to_path,
        })
        .await?;
    let texts = app.texts();
    println!(
        "{}",
        texts.format(
            "shortcuts.installed",
            &[("dir", &home_relative(&status.dir))]
        )
    );
    println!();
    print_status(texts, &status);
    if status.dir_on_path == Some(true) {
        println!();
        anstream::println!("{DIM}{}{DIM:#}", texts.get("shortcuts.hint_new_terminal"));
    }
    Ok(0)
}

fn print_json(status: &ShortcutStatus) -> Result<(), Failure> {
    let text = serde_json::to_string_pretty(status)
        .map_err(|error| Failure::Api(ApiError::internal(error.to_string())))?;
    println!("{text}");
    Ok(())
}

pub(crate) fn print_status(texts: Texts, status: &ShortcutStatus) {
    let dir = home_relative(&status.dir);
    if status.installed {
        println!(
            "{}",
            texts.format("shortcuts.installed_in", &[("dir", &dir)])
        );
    } else {
        println!(
            "{}",
            texts.format("shortcuts.not_installed", &[("dir", &dir)])
        );
    }
    if let Some(shell) = &status.shell {
        println!("{}", texts.format("shortcuts.shell", &[("shell", shell)]));
    }
    print_path(texts, status);
    if let Some(file) = &status.rc_file {
        println!(
            "{}",
            texts.format("shortcuts.rc_file", &[("file", &home_relative(file))])
        );
    }
    if status.manager_name == ManagerName::ClaudeManager {
        println!("{}", texts.get("shortcuts.manager_renamed"));
    }
    println!();
    let width = status
        .commands
        .iter()
        .map(|command| command.name.width())
        .max()
        .unwrap_or(0);
    for command in &status.commands {
        print_command(texts, status, command, width);
    }
    let manager = manager(status);
    let hint = if !status.installed {
        Some(texts.format("shortcuts.hint_install", &[("manager", &manager)]))
    } else if status.dir_on_path == Some(false) {
        Some(texts.format("shortcuts.hint_path", &[("manager", &manager)]))
    } else {
        None
    };
    if let Some(hint) = hint {
        println!();
        anstream::println!("{DIM}{hint}{DIM:#}");
    }
}

/// The command hints are spelled with: the installed manager command, else the name this
/// program was started as.
fn manager(status: &ShortcutStatus) -> String {
    if status.installed {
        status.manager_name.as_str().to_owned()
    } else {
        invoked_manager_name().unwrap_or_else(|| "cm".to_owned())
    }
}

/// `path` with `.` and `..` steps worked out on the text, as a shell's `cd` does.
fn lexically_normal(path: &Path) -> PathBuf {
    let mut normal = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                normal.pop();
            }
            other => normal.push(other),
        }
    }
    normal
}

fn print_path(texts: Texts, status: &ShortcutStatus) {
    match (status.dir_on_path, status.shell_problem) {
        (Some(true), _) => anstream::println!("{GOOD}✓{GOOD:#} {}", texts.get("shortcuts.path_ok")),
        (Some(false), _) => {
            anstream::println!("{WARN}⚠{WARN:#} {}", texts.get("shortcuts.path_missing"));
        }
        (None, problem) => {
            let key = match problem {
                Some(ShellProblem::TimedOut) => "shortcuts.path_unknown.timed_out",
                Some(ShellProblem::Failed) => "shortcuts.path_unknown.failed",
                Some(ShellProblem::Unsupported) | None => "shortcuts.path_unknown.unsupported",
            };
            anstream::println!("{DIM}ℹ{DIM:#} {}", texts.get(key));
        }
    }
}

fn print_command(texts: Texts, status: &ShortcutStatus, command: &CommandStatus, width: usize) {
    let name = &command.name;
    // Details line up in one column; names without one are not padded.
    let padded = format!("{name}{}", " ".repeat(width.saturating_sub(name.width())));
    let link_problem = match command.link {
        LinkState::Installed => None,
        LinkState::Missing if !status.installed => None,
        LinkState::Missing => {
            Some(texts.format("shortcuts.link.missing", &[("manager", &manager(status))]))
        }
        LinkState::Broken => {
            Some(texts.format("shortcuts.link.broken", &[("manager", &manager(status))]))
        }
        LinkState::Conflict => {
            let path = home_relative(&format!("{}/{}", status.dir, command.name));
            Some(texts.format("shortcuts.link.conflict", &[("path", &path)]))
        }
    };
    if let Some(problem) = link_problem {
        anstream::println!("  {BAD}✗{BAD:#} {padded}  {problem}");
        return;
    }
    let runs = command
        .resolution
        .as_ref()
        .and_then(|resolution| what_runs(texts, resolution, status.installed));
    match (runs, status.installed) {
        (Some(runs), _) => anstream::println!("  {WARN}⚠{WARN:#} {padded}  {runs}"),
        (None, true) => anstream::println!("  {GOOD}✓{GOOD:#} {name}"),
        (None, false) => anstream::println!("  {DIM}·{DIM:#} {name}"),
    }
}

/// Why the name does not run its link in a new terminal, if it doesn't.
fn what_runs(texts: Texts, resolution: &Resolution, is_installed: bool) -> Option<String> {
    Some(match resolution {
        Resolution::Ours => return None,
        Resolution::NotFound if !is_installed => return None,
        Resolution::NotFound => texts.get("shortcuts.runs.not_found").to_owned(),
        Resolution::Alias { definition } => {
            texts.format("shortcuts.runs.alias", &[("definition", definition)])
        }
        Resolution::Function { file: Some(file) } => texts.format(
            "shortcuts.runs.function_in",
            &[("file", &home_relative(file))],
        ),
        Resolution::Function { file: None } => texts.get("shortcuts.runs.function").to_owned(),
        Resolution::Builtin => texts.get("shortcuts.runs.builtin").to_owned(),
        Resolution::Keyword => texts.get("shortcuts.runs.keyword").to_owned(),
        Resolution::Program { path } => {
            texts.format("shortcuts.runs.program", &[("path", &home_relative(path))])
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn works_out_dots_like_cd() {
        let cases = [
            ("/Users/a/./bin", "/Users/a/bin"),
            ("/Users/a/project/../bin", "/Users/a/bin"),
            ("/Users/a/bin/", "/Users/a/bin"),
            ("/../bin", "/bin"),
        ];
        for (path, expected) in cases {
            assert_eq!(
                lexically_normal(Path::new(path)),
                Path::new(expected),
                "{path}"
            );
        }
    }
}
