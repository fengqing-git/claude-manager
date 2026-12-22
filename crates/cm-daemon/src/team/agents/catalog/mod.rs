//! Agent CLIs Claude Manager runs without an adapter of its own (`docs/delegation.md`
//! 〈agent CLI 目錄〉): each entry says how to find the program, read its version, and start one
//! unattended run that never asks for approval, and how it takes a model and an effort. The
//! task goes on stdin or as one argument, never through a shell; the plain output is read like
//! a custom program's.

mod choice;
mod entries;
mod list;
mod patch;

use std::path::Path;

use cm_proto::AgentCli;

use self::choice::Choices;
pub(in crate::team) use self::entries::CLIS;
use super::command::{Choice, Files};
use crate::update::version::{Version, is_below};

/// One agent CLI. Adding one is adding an entry to [`CLIS`].
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Cli {
    /// Stable: saved with every agent registered from it. Never rename or reuse one.
    pub(crate) id: &'static str,
    /// The product's own name, the same in every language.
    pub(crate) name: &'static str,
    /// Program names looked up on `PATH`, in order; Windows tries each `PATHEXT` extension
    /// (`.exe`, `.cmd` …) as Command Prompt does.
    pub(crate) programs: &'static [&'static str],
    /// Arguments that print its version on the first line.
    pub(crate) version: &'static [&'static str],
    /// For a program name other tools use too: what tells this CLI apart.
    pub(crate) marker: Option<Marker>,
    /// Arguments of one unattended run that never asks for approval.
    pub(crate) run: &'static [&'static str],
    pub(crate) task: Task,
    /// Set for every run, over the user's login environment.
    pub(crate) env: &'static [(&'static str, &'static str)],
    pub(crate) choices: Choices,
    /// How versions that take things otherwise do, oldest first.
    pub(crate) older: &'static [Older],
}

/// A CLI as it was before a version.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Older {
    /// `MAJOR.MINOR.PATCH`.
    pub(crate) before: &'static str,
    pub(crate) cli: Cli,
}

/// What a program must print to be this CLI: `text` (any ASCII case) in what `args` prints.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Marker {
    pub(crate) args: &'static [&'static str],
    pub(crate) text: &'static str,
}

/// How the task's text reaches the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Task {
    /// On stdin, which is then closed: no length limit, nothing on the command line.
    Stdin,
    /// As the last argument, after `run`.
    Argument,
}

impl Cli {
    /// This CLI as the version that it `said` it is takes things; as the newest when that
    /// cannot be told, or is a development build's 0.0.0.
    pub(crate) fn as_of(&'static self, said: &str) -> &'static Self {
        let version = said
            .split(|character: char| !(character.is_ascii_digit() || character == '.'))
            .find_map(Version::parse)
            .filter(|version| !is_below(*version, "0.0.1"));
        let older = version.and_then(|version| {
            let mut older = self.older.iter();
            older.find(|older| is_below(version, older.before))
        });
        older.map_or(self, |older| &older.cli)
    }

    pub(crate) fn view(&self) -> AgentCli {
        let efforts = self.choices.effort.as_ref();
        AgentCli {
            id: self.id.to_owned(),
            name: self.name.to_owned(),
            takes_model: self.choices.model.is_some(),
            lists_models: self.choices.list.is_some(),
            effort_needs_model: self.needs_model_for_effort(),
            efforts: efforts
                .map(|effort| {
                    effort
                        .levels
                        .iter()
                        .map(|&level| level.to_owned())
                        .collect()
                })
                .unwrap_or_default(),
        }
    }

    /// The program's arguments for a run given `text`, and what goes on stdin. `text` is in a
    /// file when it cannot go on the command line (Windows: a batch launcher's line keeps no
    /// line breaks, any program's at most 32,767 characters); the argument then sends the CLI
    /// there.
    pub(crate) fn launch(
        &self,
        choice: Choice<'_>,
        text: &str,
        files: Files<'_>,
    ) -> (Vec<String>, String) {
        let mut args: Vec<String> = self.run.iter().map(|arg| (*arg).to_owned()).collect();
        // Right after the subcommand: some CLIs take what follows their last option as the task.
        let at = self
            .run
            .iter()
            .position(|arg| arg.starts_with('-'))
            .unwrap_or(args.len());
        args.splice(at..at, self.options(choice, files.choice));
        match (self.task, files.text) {
            (Task::Stdin, _) => (args, text.to_owned()),
            (Task::Argument, Some(file)) => {
                args.push(format!(
                    "Your instructions and your task are in the file {}. Read that whole file \
                     first, then do what it says.",
                    file.display()
                ));
                (args, String::new())
            }
            (Task::Argument, None) => {
                // Arguments cannot hold NUL; nothing else is changed or quoted, since no
                // shell reads them.
                args.push(text.replace('\0', ""));
                (args, String::new())
            }
        }
    }

    /// A run's environment from the user's login environment: the CLI's own variables and what
    /// is chosen for the run over it, and `PWD` naming the folder it runs in. The login shell's
    /// `PWD` is the home folder, and some CLIs (OpenCode) believe it over the real working
    /// folder.
    pub(crate) fn environment(
        &self,
        env: &mut Vec<(String, String)>,
        cwd: &Path,
        choice: Choice<'_>,
    ) {
        set_variables(env, self.env);
        set_variables(env, &self.variables(choice));
        if cfg!(unix) {
            set_variables(env, &[("PWD", &cwd.display().to_string())]);
        }
    }

    /// Whether a run's text must go in a file on this computer: as an argument on Windows.
    pub(crate) fn is_written(&self) -> bool {
        cfg!(windows) && self.task == Task::Argument
    }

    /// Whether `printed` (what the marker's arguments printed) is this CLI's.
    pub(crate) fn is_marked(&self, printed: &str) -> bool {
        self.marker.as_ref().is_none_or(|marker| {
            printed
                .to_ascii_lowercase()
                .contains(&marker.text.to_ascii_lowercase())
        })
    }
}

/// Sets `variables` over those in `env`, matching names as the platform does.
pub(crate) fn set_variables(env: &mut Vec<(String, String)>, variables: &[(&str, &str)]) {
    for (name, value) in variables {
        env.retain(|(existing, _)| {
            if cfg!(windows) {
                !existing.eq_ignore_ascii_case(name)
            } else {
                existing != name
            }
        });
        env.push(((*name).to_owned(), (*value).to_owned()));
    }
}

pub(crate) fn find(id: &str) -> Option<&'static Cli> {
    CLIS.iter().find(|cli| cli.id == id)
}

/// Every CLI, for `team.agentCatalog`, in the catalog's order.
pub(crate) fn views() -> Vec<AgentCli> {
    CLIS.iter().map(Cli::view).collect()
}

#[cfg(test)]
mod tests;
