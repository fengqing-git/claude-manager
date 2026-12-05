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

/// The reasoning efforts offered, lowest first; Ultracode goes by its own command.
pub(super) const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// What a switch does with a dialog the CLI shows while it waits: answer it, or leave it to
/// the person at the computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DialogAction {
    Confirm,
    Show,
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
    pub(super) mode: PermissionModeId,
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
    /// The rows of `/model`, read once.
    pub(super) model_choices: Vec<ModelChoice>,
    /// The dialog the terminal last ended with.
    pub(super) dialog: Option<TerminalDialog>,
    pub(super) mode_switch: Option<ModeSwitch>,
    pub(super) model_switch: Option<Answering>,
    pub(super) effort_switch: Option<Answering>,
    /// The mode a new `claude` is being started in, until it says `hello`.
    pub(super) relaunching: Option<PermissionModeId>,
}

impl Controls {
    pub(super) fn new(mode: PermissionModeId) -> Self {
        Self {
            mode,
            mode_before_plan: None,
            observed_mode: None,
            model: None,
            effort: None,
            picked_model: None,
            model_options: Vec::new(),
            model_choices: Vec::new(),
            dialog: None,
            mode_switch: None,
            model_switch: None,
            effort_switch: None,
            relaunching: None,
        }
    }

    /// The tab's mode; going into plan mode remembers the mode it came from.
    pub(super) fn set_mode(&mut self, mode: PermissionModeId) {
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
        if !self.model_choices.is_empty() {
            return self.model_choices.clone();
        }
        self.model_options
            .iter()
            .map(|id| ModelChoice {
                id: id.clone(),
                label: id.clone(),
                description: None,
            })
            .collect()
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
            mode: Some(self.mode),
            modes: MODES.to_vec(),
            model: self.model.clone(),
            models: self.models(),
            effort: self.effort.clone(),
            efforts: EFFORTS.iter().map(|level| (*level).to_owned()).collect(),
            switching: is_switching.then_some(switching),
            picked_model: self.picked_model.clone(),
            model_options: self.model_options.clone(),
        }
    }
}

/// Whether the CLI's model is the one asked for: an alias names a family, an id itself.
pub(super) fn is_model_of(model: &str, asked: &str) -> bool {
    let plain = |name: &str| {
        name.split('[')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    let (running, wanted) = (plain(model), plain(asked));
    if running == wanted {
        return true;
    }
    let is_family = matches!(wanted.as_str(), "opus" | "sonnet" | "haiku" | "fable");
    is_family && running.split('-').any(|part| part == wanted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_an_alias_for_its_family_and_an_id_for_itself() {
        assert!(is_model_of("claude-opus-5-5", "opus"));
        assert!(is_model_of("claude-opus-5-5[1m]", "opus[1m]"));
        assert!(is_model_of("claude-sonnet-5-5", "claude-sonnet-5-5"));
        assert!(!is_model_of("claude-opus-5-5", "sonnet"));
        assert!(!is_model_of("claude-opus-5-5", "claude-opus-5"));
    }

    #[test]
    fn remembers_the_mode_before_plan_mode() {
        let mut controls = Controls::new(PermissionModeId::Default);
        controls.set_mode(PermissionModeId::Auto);
        controls.set_mode(PermissionModeId::Plan);
        assert_eq!(controls.mode_before_plan, Some(PermissionModeId::Auto));
        controls.set_mode(PermissionModeId::Plan);
        controls.set_mode(PermissionModeId::AcceptEdits);
        assert_eq!(controls.mode_before_plan, Some(PermissionModeId::Auto));
        assert_eq!(Controls::new(PermissionModeId::Plan).mode_before_plan, None);
    }
}
