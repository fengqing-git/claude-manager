//! Switching the mode, the model and the effort. No plugin call sets the mode: Shift+Tab does,
//! and the footer says the result, so the CLI's cycle is walked key by key while the footer can
//! be read (`modeControl.ts`). The model and the effort go through the plugin's `/model` and
//! `/effort`, which count once the CLI's answer names them (`modelSwitch.ts`, `effortSwitch.ts`);
//! a confirmation the CLI shows meanwhile is answered only when it is that very switch
//! (`terminalConfirm.ts`).

use cm_chat_proto::{CannotSend, ChatCommandResult, PermissionModeId, notice};

use super::controls::{Answering, DialogAction, ModeSwitch};
use super::effects::{CommandOutcome, CommandRefused, Request};
use super::input::TerminalDialog;
use super::timers::Purpose;
use super::{Conversation, Phase};
use crate::wire::BridgeCommand;

const SHIFT_TAB: &str = "\u{1b}[Z";
/// The order the CLI's Shift+Tab goes through (2.1.337); it passes over what it does not offer,
/// as auto mode under `disableAutoMode`. From `dontAsk`, which is not on it, the first key goes
/// to `default` (2.1.357).
const CYCLE: [PermissionModeId; 5] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Bypass,
    PermissionModeId::Auto,
];
const MAX_PRESSES: u8 = 6;
const PRESS_WAIT_MS: u64 = 1500;
/// How long after `hello` the footer may take to show the mode.
const FIRST_MODE_WAIT_MS: u64 = 10_000;
const ANSWER_WAIT_MS: u64 = 30_000;
const EFFORT_TITLE: &str = "Change effort level?";
/// What `/model` says of a name it took, also where the same model goes on: `default`, `best` and
/// `opusplan` leave to the CLI which one they stand for. No refusal says it.
const MODEL_TAKEN: &str = "Set model to ";
const MODEL_TITLE: &str = "Switch model?";
/// The CLI's word for an effort left to the model.
const AUTO_EFFORT: &str = "auto";

pub(super) fn mode_word(mode: PermissionModeId) -> &'static str {
    match mode {
        PermissionModeId::Default => "default",
        PermissionModeId::AcceptEdits => "acceptEdits",
        PermissionModeId::Plan => "plan",
        PermissionModeId::Auto => "auto",
        PermissionModeId::Bypass => "bypass",
        PermissionModeId::DontAsk => "dontAsk",
        PermissionModeId::Unknown => "unknown",
    }
}

/// The CLI's confirmation of exactly this change of effort is answered; one worded otherwise
/// is left to the person; any other dialog, a permission above all, is left alone.
fn effort_decision(dialog: &TerminalDialog, level: &str) -> Option<DialogAction> {
    if dialog.title != EFFORT_TITLE {
        return None;
    }
    let is_known = matches!(dialog.options.as_slice(), [yes, no]
        if yes.number == 1 && yes.text == format!("Yes, switch to {level}")
            && no.number == 2 && no.text.starts_with("No"));
    Some(if is_known {
        DialogAction::Confirm
    } else {
        DialogAction::Show
    })
}

/// A model switch's confirmation shows only when a hook asked for one: the person answers it.
fn model_decision(dialog: &TerminalDialog) -> Option<DialogAction> {
    (dialog.title == MODEL_TITLE).then_some(DialogAction::Show)
}

/// Whether a key pressed in `from` that showed `next` went past `target`.
fn is_passed_over(
    target: PermissionModeId,
    from: PermissionModeId,
    next: PermissionModeId,
) -> bool {
    let place = |mode| CYCLE.iter().position(|each| *each == mode);
    let (Some(target), Some(from), Some(next)) = (place(target), place(from), place(next)) else {
        return false;
    };
    let ahead = |to: usize| (to + CYCLE.len() - from) % CYCLE.len();
    (1..ahead(next)).contains(&ahead(target))
}

impl Conversation {
    fn may_switch(&self) -> Result<(), CommandRefused> {
        match self.phase {
            Phase::Active | Phase::Waiting if self.is_busy() => Err(CommandRefused::Working),
            // The `claude` that takes the mode up has yet to say `hello`.
            _ if self.relaunch.is_some() => Err(CommandRefused::Switching),
            Phase::Active => Ok(()),
            _ => Err(CommandRefused::NotReady),
        }
    }

    /// `Input::Restart`.
    pub(super) fn restart(&mut self) -> CommandOutcome {
        self.may_switch()?;
        self.begin_restart();
        Ok(ChatCommandResult::Done)
    }

    pub(super) fn set_mode(&mut self, target: PermissionModeId) -> CommandOutcome {
        let launched = self.launched_mode;
        let is_bypass_launch = launched == PermissionModeId::Bypass;
        let stays_in_bypass = target == PermissionModeId::Bypass && is_bypass_launch;
        if !stays_in_bypass && (target == PermissionModeId::Bypass || is_bypass_launch) {
            // Full access comes only with a launch: the conversation goes on in a new `claude`.
            self.may_switch()?;
            self.begin_relaunch(target);
            return Ok(ChatCommandResult::Done);
        }
        if self.relaunch.is_some() {
            return Err(CommandRefused::Switching);
        }
        if !self.is_active() {
            return Err(CommandRefused::NotReady);
        }
        if self.is_asking() {
            return Err(CommandRefused::Busy(CannotSend::InTerminal));
        }
        match &mut self.controls.mode_switch {
            // Shift+Tab pressed again before the walk ended: it walks on to the newer mode.
            Some(switch) if !switch.is_for_plan => switch.retarget(target),
            Some(_) => return Err(CommandRefused::Switching),
            None => self.begin_mode_switch(target, false),
        }
        Ok(ChatCommandResult::Done)
    }

    /// Whether the CLI may be showing a question or a menu of its own. Shift+Tab answers some:
    /// a permission's "Yes, and switch to accept edits" is that very key.
    pub(super) fn is_asking(&self) -> bool {
        self.card_need().is_some()
            || self.terminal_need().is_some()
            || self.controls.dialog.is_some()
    }

    pub(super) fn begin_mode_switch(&mut self, target: PermissionModeId, is_for_plan: bool) {
        let observed = self.controls.observed_mode;
        let start = observed.unwrap_or(self.controls.mode);
        self.controls.mode_switch = Some(ModeSwitch {
            target,
            start,
            from: start,
            presses: 0,
            is_for_plan,
        });
        match observed {
            Some(mode) if mode == target => self.finish_mode_switch(true),
            Some(_) => self.press_shift_tab(),
            // Not read yet, as right after a start: the walk begins once the footer shows.
            None => self.start_timer(Purpose::ModePress, PRESS_WAIT_MS),
        }
    }

    fn press_shift_tab(&mut self) {
        // The CLI may have come to ask something since the walk began, as for a tool's use.
        if self.is_asking() {
            self.finish_mode_switch(false);
            return;
        }
        if let Some(switch) = &mut self.controls.mode_switch {
            switch.presses += 1;
        }
        self.request(Request::Type(SHIFT_TAB.to_owned()));
        self.start_timer(Purpose::ModePress, PRESS_WAIT_MS);
    }

    /// The footer after a press: on to the target, or stop when it stalls or comes back around.
    fn mode_stepped(&mut self, next: Option<PermissionModeId>) {
        let Some(switch) = self.controls.mode_switch.clone() else {
            return;
        };
        self.timers.cancel(Purpose::ModePress);
        match next {
            Some(mode) if mode == switch.target => self.finish_mode_switch(true),
            Some(mode)
                if mode != switch.from
                    && mode != switch.start
                    && !is_passed_over(switch.target, switch.from, mode) =>
            {
                if switch.presses >= MAX_PRESSES {
                    self.finish_mode_switch(false);
                } else {
                    if let Some(switch) = &mut self.controls.mode_switch {
                        switch.from = mode;
                    }
                    self.press_shift_tab();
                }
            }
            _ => self.finish_mode_switch(false),
        }
    }

    pub(super) fn mode_press_timed_out(&mut self) {
        self.mode_stepped(self.controls.observed_mode);
    }

    fn finish_mode_switch(&mut self, is_done: bool) {
        let Some(switch) = self.controls.mode_switch.take() else {
            return;
        };
        self.timers.cancel(Purpose::ModePress);
        let mode = if is_done {
            Some(switch.target)
        } else {
            self.controls.observed_mode
        };
        if let Some(mode) = mode {
            self.controls.set_mode(mode);
        }
        if switch.is_for_plan {
            self.plan_mode_switched(switch.target, is_done);
        }
    }

    /// `claude` runs in a mode nobody named: its footer shows which.
    pub(super) fn await_first_mode(&mut self) {
        if !self.controls.is_mode_known {
            self.start_timer(Purpose::FirstMode, FIRST_MODE_WAIT_MS);
        }
    }

    /// The footer showed no mode, as where a status line of the person's takes its place: it is
    /// taken for the CLI's own default. It waits on while something else is shown there.
    pub(super) fn first_mode_timed_out(&mut self) {
        if self.is_asking() || self.controls.mode_switch.is_some() {
            self.await_first_mode();
        } else if !self.controls.is_mode_known {
            self.controls.set_mode(PermissionModeId::Default);
        }
    }

    pub(super) fn on_observed_mode(&mut self, mode: Option<PermissionModeId>) {
        self.controls.observed_mode = mode;
        match self.controls.mode_switch {
            Some(ModeSwitch {
                target,
                is_for_plan,
                presses: 0,
                ..
            }) => {
                if mode.is_some() {
                    self.begin_mode_switch(target, is_for_plan);
                }
            }
            Some(ref switch) => {
                if mode.is_some_and(|mode| mode != switch.from) {
                    self.mode_stepped(mode);
                }
            }
            None => {
                if let Some(mode) = mode {
                    self.controls.set_mode(mode);
                }
                self.plan_footer_seen();
            }
        }
    }

    pub(super) fn set_model(&mut self, model: &str) -> CommandOutcome {
        self.may_switch()?;
        if self.controls.model_switch.is_some() {
            return Err(CommandRefused::Switching);
        }
        let request_id = self.next_request_id("m");
        self.controls.model_switch = Some(Answering {
            value: model.to_owned(),
            request_id: request_id.clone(),
            watch: self.controls.watch(),
        });
        self.request(Request::Bridge(BridgeCommand::SwitchModel {
            request_id,
            model: model.to_owned(),
        }));
        self.start_timer(Purpose::ModelAnswer, ANSWER_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    pub(super) fn set_effort(&mut self, level: &str) -> CommandOutcome {
        if !self.controls.is_offered_effort(level) {
            return Err(CommandRefused::NotOffered);
        }
        self.may_switch()?;
        if self.controls.effort_switch.is_some() {
            return Err(CommandRefused::Switching);
        }
        let request_id = self.next_request_id("m");
        self.controls.effort_switch = Some(Answering {
            value: level.to_owned(),
            request_id: request_id.clone(),
            watch: self.controls.watch(),
        });
        self.request(Request::Bridge(BridgeCommand::SwitchEffort {
            request_id,
            level: level.to_owned(),
        }));
        self.start_timer(Purpose::EffortAnswer, ANSWER_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    /// The session's model, after this conversation's `/model` or a switch made elsewhere: by the
    /// person in the terminal, or, `is_auto`, by the CLI itself.
    pub(super) fn on_model(
        &mut self,
        request_id: Option<&str>,
        model: Option<&str>,
        text: &str,
        is_cache_warm: bool,
        is_auto: bool,
    ) {
        if let Some(model) = model {
            self.controls.model = Some(model.to_owned());
            // A switch this conversation did not ask for leaves the CLI's choice; the person's own
            // is what the conversation goes on with.
            if request_id.is_none() {
                self.controls.picked_model = None;
                if !is_auto {
                    self.controls.terminal_model = Some(model.to_owned());
                }
            }
        }
        match request_id {
            Some(request_id) => {
                let is_taken = text.contains(MODEL_TAKEN);
                self.switch_model_answered(request_id, model, is_taken, text);
            }
            // One on its way is told of so too, ahead of its answer.
            None if self.controls.model_switch.is_none() && !is_auto => self.chosen_here(),
            None => {}
        }
        let Some(switch) = self.controls.model_switch.clone() else {
            return;
        };
        if request_id != Some(switch.request_id.as_str()) {
            return;
        }
        self.controls.model_switch = None;
        self.timers.cancel(Purpose::ModelAnswer);
        let is_named = model.is_some_and(|model| self.controls.is_model_of(model, &switch.value));
        if is_named || text.contains(MODEL_TAKEN) {
            self.controls.picked_model = Some(switch.value.clone());
            self.controls.terminal_model = None;
        }
        if is_named && is_cache_warm {
            self.add_notice(notice::MODEL_REREAD, &switch.value);
        }
    }

    /// The effort the CLI set; `auto` leaves it to the model, which the next request names.
    pub(super) fn on_effort(&mut self, request_id: Option<&str>, level: Option<&str>, text: &str) {
        if let Some(level) = level {
            self.controls.effort = (level != AUTO_EFFORT).then(|| level.to_owned());
        }
        match request_id {
            Some(request_id) => self.switch_effort_answered(request_id, level, text),
            None if self.controls.effort_switch.is_none() => self.chosen_here(),
            None => {}
        }
        let Some(switch) = self.controls.effort_switch.clone() else {
            return;
        };
        if request_id != Some(switch.request_id.as_str()) {
            return;
        }
        self.controls.effort_switch = None;
        self.timers.cancel(Purpose::EffortAnswer);
        let is_done = level == Some(switch.value.as_str());
        if is_done && switch.watch.done == Some(DialogAction::Confirm) {
            self.add_notice(notice::EFFORT_REREAD, &switch.value);
        }
    }

    pub(super) fn model_switch_timed_out(&mut self) {
        let Some(switch) = self.controls.model_switch.take() else {
            return;
        };
        if self.waits_on_for_switch(&switch.request_id) {
            self.controls.model_switch = Some(switch);
            self.start_timer(Purpose::ModelAnswer, ANSWER_WAIT_MS);
        }
    }

    pub(super) fn effort_switch_timed_out(&mut self) {
        let Some(switch) = self.controls.effort_switch.take() else {
            return;
        };
        if self.waits_on_for_switch(&switch.request_id) {
            self.controls.effort_switch = Some(switch);
            self.start_timer(Purpose::EffortAnswer, ANSWER_WAIT_MS);
        }
    }

    /// The CLI only now comes to a switch: it has the whole time to answer again.
    pub(super) fn wait_for_switch_again(&mut self) {
        if self.controls.model_switch.is_some() {
            self.start_timer(Purpose::ModelAnswer, ANSWER_WAIT_MS);
        }
        if self.controls.effort_switch.is_some() {
            self.start_timer(Purpose::EffortAnswer, ANSWER_WAIT_MS);
        }
    }

    /// The dialog the terminal ends with: a switch waiting on the CLI acts on a new one once.
    pub(super) fn on_dialog(&mut self, dialog: Option<TerminalDialog>) {
        if dialog.is_none() {
            self.is_dialog_waiting = false;
        }
        self.controls.dialog = dialog.clone();
        let mut actions = Vec::new();
        let effort = self.controls.effort_switch.as_mut();
        let model = self.controls.model_switch.as_mut();
        for (switch, is_effort) in [(effort, true), (model, false)] {
            let Some(switch) = switch else { continue };
            if switch.watch.done.is_some() {
                continue;
            }
            if !switch.watch.is_armed {
                switch.watch.is_armed = dialog.is_none();
                continue;
            }
            let Some(dialog) = &dialog else { continue };
            let action = if is_effort {
                effort_decision(dialog, &switch.value)
            } else {
                model_decision(dialog)
            };
            if let Some(action) = action {
                switch.watch.done = Some(action);
                actions.push(action);
            }
        }
        actions.extend(self.fast_dialog(dialog.as_ref()));
        for action in actions {
            match action {
                DialogAction::Confirm => self.request(Request::Type("1".to_owned())),
                DialogAction::Show => self.is_dialog_waiting = true,
            }
        }
    }
}
