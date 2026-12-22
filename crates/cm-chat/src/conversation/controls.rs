//! The session's permission mode, model and effort, what may be picked of them, and the switches
//! on their way (`protocol.md`, 對照表: `step` `model` `effort` `models` → `ControlsChanged`).

use cm_chat_proto::{ChatControls, ModelChoice, PermissionModeId, Switching};

use super::input::TerminalDialog;

pub(super) const MODES: [PermissionModeId; 5] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Auto,
    PermissionModeId::Bypass,
];

/// The efforts offered, lowest first, while the CLI has not said which ones its models take;
/// Ultracode goes by its own command.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// What a switch does with a dialog the CLI shows while it waits: answer it, or leave it to
/// the person at the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogAction {
    Confirm,
    Show,
}

/// A model's name without what follows it in brackets, for comparing.
fn plain(name: &str) -> String {
    name.split('[')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Watches for a dialog that opens after a switch was sent; one open already is someone else's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Watch {
    pub(super) is_armed: bool,
    pub(super) done: Option<DialogAction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ModeSwitch {
    pub(super) target: PermissionModeId,
    pub(super) start: PermissionModeId,
    pub(super) from: PermissionModeId,
    /// The keys pressed for it; none while the footer is still to be read.
    pub(super) presses: u8,
    /// An approved plan asked for it: a failure says so.
    pub(super) is_for_plan: bool,
}

impl ModeSwitch {
    /// The walk goes on to `target`; a key in flight counts as the first one towards it.
    pub(super) fn retarget(&mut self, target: PermissionModeId) {
        self.target = target;
        self.start = self.from;
        self.presses = self.presses.min(1);
    }
}

/// A switch the plugin runs, waiting for the CLI's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Answering {
    pub(super) value: String,
    pub(super) request_id: String,
    pub(super) watch: Watch,
}

#[derive(Debug, Clone)]
pub(super) struct Controls {
    /// The CLI's own default until it is known.
    pub(super) mode: PermissionModeId,
    pub(super) is_mode_known: bool,
    /// The mode before plan mode, for what an approved plan goes on in.
    pub(super) mode_before_plan: Option<PermissionModeId>,
    /// What the footer last showed; none while it is hidden.
    pub(super) observed_mode: Option<PermissionModeId>,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    /// The model as this conversation named it to the CLI, in that spelling; none when the CLI
    /// picked it or it moved some other way since.
    pub(super) picked_model: Option<String>,
    /// What the CLI's own model menu lists.
    pub(super) model_options: Vec<String>,
    /// What the account's Claude Code offers, as the daemon read it; empty when unknown.
    pub(super) offered: Vec<ModelChoice>,
    /// The dialog the terminal last ended with.
    pub(super) dialog: Option<TerminalDialog>,
    pub(super) mode_switch: Option<ModeSwitch>,
    pub(super) model_switch: Option<Answering>,
    pub(super) effort_switch: Option<Answering>,
    /// The mode a new `claude` is being started in, until it says `hello`.
    pub(super) relaunching: Option<PermissionModeId>,
}

impl Controls {
    pub(super) fn new(mode: Option<PermissionModeId>, offered: Vec<ModelChoice>) -> Self {
        Self {
            mode: mode.unwrap_or(PermissionModeId::Default),
            is_mode_known: mode.is_some(),
            mode_before_plan: None,
            observed_mode: None,
            model: None,
            effort: None,
            picked_model: None,
            model_options: Vec::new(),
            offered,
            dialog: None,
            mode_switch: None,
            model_switch: None,
            effort_switch: None,
            relaunching: None,
        }
    }

    /// The tab's mode; going into plan mode remembers the mode it came from.
    pub(super) fn set_mode(&mut self, mode: PermissionModeId) {
        self.is_mode_known = true;
        if self.mode == mode {
            return;
        }
        if mode == PermissionModeId::Plan {
            self.mode_before_plan = Some(self.mode);
        }
        self.mode = mode;
    }

    pub(super) fn end_switches(&mut self) {
        self.mode_switch = None;
        self.model_switch = None;
        self.effort_switch = None;
        self.relaunching = None;
    }

    pub(super) fn watch(&self) -> Watch {
        Watch {
            is_armed: self.dialog.is_none(),
            done: None,
        }
    }

    fn models(&self) -> Vec<ModelChoice> {
        if !self.offered.is_empty() {
            return self.offered.clone();
        }
        self.model_options
            .iter()
            .map(|id| ModelChoice {
                id: id.clone(),
                label: id.clone(),
                ..ModelChoice::default()
            })
            .collect()
    }

    /// The row of the model the CLI runs on, however it was named.
    fn running(&self) -> Option<&ModelChoice> {
        let row = |name: &str| {
            let name = plain(name);
            self.offered.iter().find(|choice| {
                plain(&choice.id) == name
                    || choice
                        .model
                        .as_deref()
                        .is_some_and(|full| plain(full) == name)
            })
        };
        match (&self.model, &self.picked_model) {
            (Some(model), _) => row(model),
            (None, picked) => row(picked.as_deref()?),
        }
    }

    /// The efforts the running model takes; every level the CLI named when it is not listed, or
    /// the known ones when the CLI named none.
    pub(super) fn efforts(&self) -> Vec<String> {
        if let Some(efforts) = self.running().and_then(|row| row.efforts.clone()) {
            return efforts;
        }
        let mut named: Vec<String> = Vec::new();
        for effort in self.listed_efforts() {
            if !named.contains(effort) {
                named.push(effort.clone());
            }
        }
        if named.is_empty() {
            named.extend(EFFORTS.iter().map(|level| (*level).to_owned()));
        }
        named
    }

    /// Every level the listed models take, repeats included.
    fn listed_efforts(&self) -> impl Iterator<Item = &String> {
        self.offered
            .iter()
            .flat_map(|row| row.efforts.iter().flatten())
    }

    /// Whether `level` may be asked for: any listed model's too, for one whose switch is on its
    /// way.
    pub(super) fn is_offered_effort(&self, level: &str) -> bool {
        self.efforts().iter().any(|effort| effort == level)
            || self.listed_efforts().any(|effort| effort == level)
    }

    /// Whether the CLI's model is the one asked for: an alias is a part of the model's name, a
    /// listed id stands for the model its row names, and any other id for itself.
    pub(super) fn is_model_of(&self, model: &str, asked: &str) -> bool {
        let (running, wanted) = (plain(model), plain(asked));
        let is_alias = wanted != "claude" && wanted.bytes().all(|byte| byte.is_ascii_lowercase());
        running == wanted
            || (is_alias && running.split('-').any(|part| part == wanted))
            || self.offered.iter().any(|row| {
                plain(&row.id) == wanted
                    && row
                        .model
                        .as_deref()
                        .is_some_and(|full| plain(full) == running)
            })
    }

    pub(super) fn view(&self) -> ChatControls {
        let switching = Switching {
            mode: self
                .mode_switch
                .as_ref()
                .map(|switch| switch.target)
                .or(self.relaunching),
            model: self
                .model_switch
                .as_ref()
                .map(|switch| switch.value.clone()),
            effort: self
                .effort_switch
                .as_ref()
                .map(|switch| switch.value.clone()),
        };
        let is_switching =
            switching.mode.is_some() || switching.model.is_some() || switching.effort.is_some();
        ChatControls {
            mode: self.is_mode_known.then_some(self.mode),
            modes: MODES.to_vec(),
            model: self.model.clone(),
            models: self.models(),
            effort: self.effort.clone(),
            efforts: self.efforts(),
            switching: is_switching.then_some(switching),
            picked_model: self.picked_model.clone(),
            model_options: self.model_options.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, model: &str, efforts: &[&str]) -> ModelChoice {
        ModelChoice {
            id: id.to_owned(),
            label: id.to_owned(),
            model: Some(model.to_owned()),
            efforts: Some(efforts.iter().map(|level| (*level).to_owned()).collect()),
            ..ModelChoice::default()
        }
    }

    fn offering(offered: Vec<ModelChoice>) -> Controls {
        Controls::new(Some(PermissionModeId::Default), offered)
    }

    #[test]
    fn takes_an_alias_for_a_part_of_the_name_and_an_id_for_itself() {
        let controls = offering(Vec::new());
        for (model, asked) in [
            ("claude-opus-5-5", "opus"),
            ("claude-opus-5-5[1m]", "opus[1m]"),
            ("claude-sonnet-5-5", "claude-sonnet-5-5"),
            // One this app has never heard of.
            ("claude-sonata-7", "sonata"),
        ] {
            assert!(controls.is_model_of(model, asked), "{model} for {asked}");
        }
        for (model, asked) in [
            ("claude-opus-5-5", "sonnet"),
            ("claude-opus-5-5", "claude-opus-5"),
            ("claude-opus-5-5", "claude"),
            ("claude-opus-5-5", "5"),
            ("claude-opus-5-5", "default"),
            ("claude-opus-5-5", ""),
        ] {
            assert!(!controls.is_model_of(model, asked), "{model} for {asked}");
        }
    }

    #[test]
    fn takes_a_listed_id_for_the_model_its_row_names() {
        let controls = offering(vec![row("default", "claude-opus-6", &[])]);
        assert!(controls.is_model_of("claude-opus-6", "default"));
        assert!(controls.is_model_of("claude-opus-6[1m]", "default"));
        assert!(!controls.is_model_of("claude-sonnet-6", "default"));
    }

    #[test]
    fn offers_the_running_models_own_efforts() {
        let mut controls = offering(vec![
            row("opus", "claude-opus-6", &["low", "high", "ultra"]),
            row("sonnet", "claude-sonnet-6", &["low", "medium"]),
            row("haiku", "claude-haiku-5", &[]),
        ]);
        let every = ["low", "high", "ultra", "medium"];
        for (model, picked, efforts) in [
            (Some("claude-opus-6[1m]"), None, &every[..3]),
            (Some("claude-sonnet-6"), Some("opus"), &["low", "medium"]),
            (Some("claude-haiku-5"), None, &[]),
            (None, Some("sonnet"), &["low", "medium"]),
            // Not listed, or not known yet: whatever any of them takes.
            (Some("claude-opus-4"), None, &every),
            (None, None, &every),
        ] {
            controls.model = model.map(str::to_owned);
            controls.picked_model = picked.map(str::to_owned);
            assert_eq!(controls.efforts(), efforts, "{model:?} {picked:?}");
        }
        assert_eq!(offering(Vec::new()).efforts(), EFFORTS);
    }

    #[test]
    fn takes_any_level_a_listed_model_takes() {
        let mut controls = offering(vec![
            row("opus", "claude-opus-6", &["low", "ultra"]),
            row("haiku", "claude-haiku-5", &[]),
        ]);
        controls.model = Some("claude-haiku-5".to_owned());
        assert!(controls.is_offered_effort("ultra"));
        assert!(!controls.is_offered_effort("max"));
        assert!(offering(Vec::new()).is_offered_effort("max"));
    }

    #[test]
    fn remembers_the_mode_before_plan_mode() {
        let mut controls = Controls::new(Some(PermissionModeId::Default), Vec::new());
        controls.set_mode(PermissionModeId::Auto);
        controls.set_mode(PermissionModeId::Plan);
        assert_eq!(controls.mode_before_plan, Some(PermissionModeId::Auto));
        controls.set_mode(PermissionModeId::Plan);
        controls.set_mode(PermissionModeId::AcceptEdits);
        assert_eq!(controls.mode_before_plan, Some(PermissionModeId::Auto));
        let started = Controls::new(Some(PermissionModeId::Plan), Vec::new());
        assert_eq!(started.mode_before_plan, None);
    }
}
