//! What a person or a lead may choose for one run of a catalog CLI (`docs/delegation.md`
//! 〈目錄 CLI 的模型與推理強度〉): a model and a reasoning effort, each in the CLI's own words.
//! A model may be typed, so it is untrusted: it is checked when it is saved and again right
//! before a run, and only ever becomes an argument of its own, never through a shell.

use std::path::Path;

use cm_proto::is_effort_word;

use super::list::List;
use super::{Cli, patch};
use crate::team::agents::command::Choice;
use crate::team::{limits, stream};

/// How a CLI takes a model and an effort for one run, leaving the user's own settings alone.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Choices {
    pub(crate) model: Option<Setting>,
    /// Arguments that go with a model, so that it is chosen for that run alone.
    pub(crate) with_model: &'static [&'static str],
    /// Variables that go with a model, for the same.
    pub(crate) env_with_model: &'static [(&'static str, &'static str)],
    pub(crate) effort: Option<Effort>,
    /// How it says which models it has, without using any.
    pub(crate) list: Option<List>,
}

/// Where a chosen value goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Setting {
    /// The argument after this option.
    Option(&'static str),
    /// This variable of the run's environment.
    Variable(&'static str),
    /// The end of the model's own argument, after this; only an effort.
    Suffix(&'static str),
    /// A patch file named after this option ([`patch`]), which chooses the model and the effort
    /// together.
    Patch(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Effort {
    pub(crate) setting: Setting,
    /// The words it takes, lowest first. A model may lack some of them.
    pub(crate) levels: &'static [&'static str],
    /// Whether the words are each model's own: `levels` are the usual ones, and any other may
    /// be one too.
    pub(crate) is_by_model: bool,
    /// Whether it is taken only along with a model.
    pub(crate) needs_model: bool,
}

/// A choice as a CLI takes it.
struct Chosen<'a> {
    model: Option<(Setting, &'a str)>,
    effort: Option<(Setting, &'a str)>,
}

/// A CLI that documents no way to choose either for one run.
pub(super) const NONE: Choices = Choices {
    model: None,
    with_model: &[],
    env_with_model: &[],
    effort: None,
    list: None,
};

impl Cli {
    /// A model as entered for an agent of this CLI, or why it cannot be one.
    pub(crate) fn checked_model(&self, model: &str) -> Result<String, String> {
        if self.choices.model.is_none() {
            return Err(format!(
                "{} takes no model for a run; it uses its own setting, so leave the model empty",
                self.name
            ));
        }
        limits::cli_model(model).map_err(|why| match &self.choices.effort {
            Some(_) => format!("{why}; a reasoning effort is named apart from it"),
            None => why,
        })
    }

    /// An effort as entered for an agent of this CLI. Which ones a model takes is the CLI's to
    /// say.
    pub(crate) fn checked_effort(&self, effort: &str) -> Result<String, String> {
        let Some(known) = &self.choices.effort else {
            return Err(format!(
                "{} takes no reasoning effort for a run; it uses its own setting, so leave the \
                 effort empty",
                self.name
            ));
        };
        if known.levels.contains(&effort) || (known.is_by_model && is_effort_word(effort)) {
            return Ok(effort.to_owned());
        }
        Err(format!(
            "{} is not an effort {} takes: {}",
            stream::clean(effort, 30),
            self.name,
            known.levels.join(", ")
        ))
    }

    /// [`Cli::checked_effort`] for a run that has a model, or has none.
    pub(crate) fn checked_effort_with(
        &self,
        effort: &str,
        has_model: bool,
    ) -> Result<String, String> {
        let effort = self.checked_effort(effort)?;
        if has_model || !self.needs_model_for_effort() {
            return Ok(effort);
        }
        Err(format!(
            "{} takes a reasoning effort only together with a model; name the model too, or \
             leave the effort empty",
            self.name
        ))
    }

    /// Whether an effort can only be chosen together with a model.
    pub(crate) fn needs_model_for_effort(&self) -> bool {
        self.choices
            .effort
            .as_ref()
            .is_some_and(|effort| effort.needs_model)
    }

    /// What `choice` comes to for one run. A value that this CLI does not take, or that could be
    /// read as anything but a value, is left out: the run then uses the CLI's own setting.
    fn chosen<'a>(&self, choice: Choice<'a>) -> Chosen<'a> {
        let is_kept = |what: &str, is_value: bool| {
            if !is_value {
                tracing::warn!(cli = self.id, what, "a choice that is none was left out");
            }
            is_value
        };
        let model = self.choices.model.zip(choice.model);
        let model = model.filter(|(_, model)| is_kept("model", limits::cli_model(model).is_ok()));
        let effort = self.choices.effort.as_ref().map(|effort| effort.setting);
        let effort = effort.zip(choice.effort).filter(|(_, effort)| {
            let has_model = model.is_some() || !self.needs_model_for_effort();
            is_kept("effort", has_model && is_effort_word(effort))
        });
        Chosen { model, effort }
    }

    /// The arguments that choose a model and an effort. `patch` is the file that holds what
    /// [`Cli::patch`] says.
    pub(super) fn options(&self, choice: Choice<'_>, patch: Option<&Path>) -> Vec<String> {
        let Chosen { model, effort } = self.chosen(choice);
        let mut options = Vec::new();
        match (model, patch) {
            (Some((Setting::Option(option), model)), _) => {
                let model = match effort {
                    Some((Setting::Suffix(mark), effort)) => format!("{model}{mark}{effort}"),
                    _ => model.to_owned(),
                };
                options.extend([option.to_owned(), model]);
            }
            (Some((Setting::Patch(option), _)), Some(patch)) => {
                options.extend([option.to_owned(), patch.display().to_string()]);
            }
            _ => {}
        }
        if model.is_some() {
            options.extend(self.choices.with_model.iter().map(|&arg| arg.to_owned()));
        }
        if let Some((Setting::Option(option), effort)) = effort {
            options.extend([option.to_owned(), effort.to_owned()]);
        }
        options
    }

    /// The variables that choose a model and an effort.
    pub(super) fn variables<'a>(&self, choice: Choice<'a>) -> Vec<(&'static str, &'a str)> {
        let Chosen { model, effort } = self.chosen(choice);
        let mut variables = Vec::new();
        if model.is_some() {
            variables.extend_from_slice(self.choices.env_with_model);
        }
        for (setting, value) in [model, effort].into_iter().flatten() {
            if let Setting::Variable(name) = setting {
                variables.push((name, value));
            }
        }
        variables
    }

    /// What the file says that chooses a model, for a CLI that takes one only so.
    pub(crate) fn patch(&self, choice: Choice<'_>) -> Option<String> {
        let Chosen { model, effort } = self.chosen(choice);
        match model? {
            (Setting::Patch(_), model) => {
                Some(patch::text(model, effort.map(|(_, effort)| effort)))
            }
            _ => None,
        }
    }
}
