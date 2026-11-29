//! Agent CLIs Claude Manager runs without an adapter of its own (`docs/delegation.md`
//! 〈agent CLI 目錄〉): each entry says how to find the program, read its version, and start one
//! unattended run that never asks for approval. The task goes on stdin or as one argument,
//! never through a shell; the plain output is read like a custom program's.

mod entries;

use std::path::Path;

use cm_proto::AgentCli;

pub(in crate::team) use self::entries::CLIS;

/// One agent CLI. Adding one is adding an entry to [`CLIS`].
#[derive(Debug, PartialEq, Eq)]
pub(in crate::team) struct Cli {
    /// Stable: saved with every agent registered from it. Never rename or reuse one.
    pub(in crate::team) id: &'static str,
    /// The product's own name, the same in every language.
    pub(in crate::team) name: &'static str,
    /// Program names looked up on `PATH`, in order; Windows tries each `PATHEXT` extension
    /// (`.exe`, `.cmd` …) as Command Prompt does.
    pub(in crate::team) programs: &'static [&'static str],
    /// Arguments that print its version on the first line.
    pub(in crate::team) version: &'static [&'static str],
    /// For a program name other tools use too: what tells this CLI apart.
    pub(in crate::team) marker: Option<Marker>,
    /// Arguments of one unattended run that never asks for approval.
    pub(in crate::team) run: &'static [&'static str],
    pub(in crate::team) task: Task,
    /// Set for every run, over the user's login environment.
    pub(in crate::team) env: &'static [(&'static str, &'static str)],
}

/// What a program must print to be this CLI: `text` (any ASCII case) in what `args` prints.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::team) struct Marker {
    pub(in crate::team) args: &'static [&'static str],
    pub(in crate::team) text: &'static str,
}

/// How the task's text reaches the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Task {
    /// On stdin, which is then closed: no length limit, nothing on the command line.
    Stdin,
    /// As the last argument, after `run`.
    Argument,
}

impl Cli {
    pub(in crate::team) fn view(&self) -> AgentCli {
        AgentCli {
            id: self.id.to_owned(),
            name: self.name.to_owned(),
        }
    }

    /// The program's arguments for a run given `text`, and what goes on stdin. `written` is
    /// the file holding `text` when it cannot go on the command line (Windows: a batch
    /// launcher's line keeps no line breaks, any program's at most 32,767 characters); the
    /// argument then sends the CLI there.
    pub(in crate::team) fn launch(
        &self,
        text: &str,
        written: Option<&Path>,
    ) -> (Vec<String>, String) {
        let mut args: Vec<String> = self.run.iter().map(|arg| (*arg).to_owned()).collect();
        match (self.task, written) {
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

    /// A run's environment from the user's login environment: the CLI's own variables over
    /// it, and `PWD` naming the folder it runs in. The login shell's `PWD` is the home folder,
    /// and some CLIs (OpenCode) believe it over the real working folder.
    pub(in crate::team) fn environment(&self, env: &mut Vec<(String, String)>, cwd: &Path) {
        set_variables(env, self.env);
        if cfg!(unix) {
            set_variables(env, &[("PWD", &cwd.display().to_string())]);
        }
    }

    /// Whether a run's text must go in a file on this computer: as an argument on Windows.
    pub(in crate::team) fn is_written(&self) -> bool {
        cfg!(windows) && self.task == Task::Argument
    }

    /// Whether `printed` (what the marker's arguments printed) is this CLI's.
    pub(in crate::team) fn is_marked(&self, printed: &str) -> bool {
        self.marker.as_ref().is_none_or(|marker| {
            printed
                .to_ascii_lowercase()
                .contains(&marker.text.to_ascii_lowercase())
        })
    }
}

/// Sets `variables` over those in `env`, matching names as the platform does.
pub(in crate::team) fn set_variables(env: &mut Vec<(String, String)>, variables: &[(&str, &str)]) {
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

pub(in crate::team) fn find(id: &str) -> Option<&'static Cli> {
    CLIS.iter().find(|cli| cli.id == id)
}

/// Every CLI, for `team.agentCatalog`, in the catalog's order.
pub(in crate::team) fn views() -> Vec<AgentCli> {
    CLIS.iter().map(Cli::view).collect()
}

#[cfg(test)]
mod tests;
