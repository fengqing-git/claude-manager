//! A switch of the model, the effort or both that the conversation this one was opened from asks
//! for (`docs/daemon-chat/remote.md`, 子對話). It cuts no turn short: it goes once the session is
//! idle, ahead of whatever waits to be sent, so that the next turn runs on what was asked for.
//! The model goes first, the effort once that model is in force, both the way the model menu's
//! own switches go ([`super::switch`]). What is chosen in this conversation itself meanwhile
//! counts, and what had yet to go of the switch is void.

use cm_chat_proto::ChatCommandResult;
use serde::{Deserialize, Serialize};

use super::Conversation;
use super::effects::{CommandOutcome, CommandRefused};
use super::timers::Purpose;

/// After a turn the CLI first takes what was typed into its own queue meanwhile: a `/model` of the
/// person's among it is heard of within this long.
const REST_MS: u64 = 300;

/// What is asked for, at least one of the two.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WantedSwitch {
    /// As `/model` takes it: an alias or a full name.
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The model is one the asker's own model menu lists: a conversation whose menu does not
    /// have it turns it down. Any other, which the asker itself runs on, is the CLI's to judge.
    pub is_from_menu: bool,
}

/// How far one part of the switch came.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SwitchStanding {
    /// It goes once nothing runs and nothing is asked.
    Waiting,
    /// The CLI has it and did not answer yet.
    Asked,
    Done,
    /// It was so before: the CLI was not asked.
    Already,
    /// Fast mode is on, which the model does not have.
    NoFast,
    /// The model menu here does not have that model, or the model does not take that effort.
    NotOffered,
    /// The CLI turned it down, in its own words where it gave any.
    Refused {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The CLI said nothing in time. It may still act on it.
    Unanswered,
    /// Something else was chosen in the conversation itself before it went.
    Overridden,
    /// The effort for a model that was not switched.
    LeftOut,
}

impl SwitchStanding {
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Waiting | Self::Asked)
    }

    /// The session runs on what was asked for.
    pub fn is_in_force(&self) -> bool {
        matches!(self, Self::Done | Self::Already)
    }

    /// It is over, and what was asked for is not in force, for no choice of the person's.
    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            Self::NoFast
                | Self::NotOffered
                | Self::Refused { .. }
                | Self::Unanswered
                | Self::LeftOut
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwitchPart {
    pub value: String,
    pub standing: SwitchStanding,
}

impl SwitchPart {
    fn new(value: String) -> Self {
        Self {
            value,
            standing: SwitchStanding::Waiting,
        }
    }

    /// It came into force, or what it asked for `is_so` by now.
    fn is_met(&self, is_so: impl Fn(&str) -> bool) -> bool {
        self.standing.is_in_force() || (!self.standing.is_open() && is_so(&self.value))
    }
}

/// What became of the last switch asked for, part by part; none for one that was not asked for.
/// The service keeps it for a restart.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SwitchReport {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<SwitchPart>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<SwitchPart>,
}

impl SwitchReport {
    /// The model's part, then the effort's.
    pub fn parts(&self) -> impl Iterator<Item = &SwitchPart> {
        self.model.iter().chain(&self.effort)
    }

    pub fn is_open(&self) -> bool {
        self.parts().any(|part| part.standing.is_open())
    }

    pub fn has_failed(&self) -> bool {
        self.parts().any(|part| part.standing.is_failure())
    }
}

#[derive(Debug, Default)]
pub(super) struct Wanted {
    report: SwitchReport,
    /// The bridge's request for the part that went last.
    request: Option<String>,
    /// The full name the model goes by next: to this `claude`, older than the list of models, the
    /// alias asked for still stands for an earlier one.
    full_name: Option<String>,
    /// What the CLI queued itself goes first after a turn, until the rest's timer goes off: by
    /// the computer's clock, which may be set back, it could last for hours.
    is_resting: bool,
    /// Whoever asked knows how it ended.
    is_told: bool,
}

/// The value of a part that has yet to go.
fn waiting(part: &Option<SwitchPart>) -> Option<&str> {
    part.as_ref()
        .filter(|part| part.standing == SwitchStanding::Waiting)
        .map(|part| part.value.as_str())
}

/// The value of a part that has yet to come into force.
fn coming(part: &Option<SwitchPart>) -> Option<&str> {
    part.as_ref()
        .filter(|part| part.standing.is_open())
        .map(|part| part.value.as_str())
}

impl Wanted {
    /// The newer word on each part counts; a part it does not name still goes, an effort after
    /// the newer model.
    fn ask(&mut self, wanted: WantedSwitch) {
        let before = std::mem::take(&mut self.report);
        let before = if before.is_open() {
            before
        } else {
            SwitchReport::default()
        };
        self.report = match (wanted.model, wanted.effort) {
            (Some(model), effort) => SwitchReport {
                model: Some(SwitchPart::new(model)),
                effort: effort
                    .or_else(|| before.effort.map(|part| part.value))
                    .map(SwitchPart::new),
            },
            (None, effort) => SwitchReport {
                model: before.model,
                effort: effort.map(SwitchPart::new).or(before.effort),
            },
        };
        self.full_name = None;
        self.is_told = false;
    }

    pub(super) fn is_open(&self) -> bool {
        self.report.is_open()
    }

    fn is_asked(&self) -> bool {
        self.report
            .parts()
            .any(|part| part.standing == SwitchStanding::Asked)
    }

    /// The part that waits for the answer to `request`, or did when its time ran out.
    fn answered(&mut self, request: &str) -> Option<&mut SwitchPart> {
        if self.request.as_deref() != Some(request) {
            return None;
        }
        [&mut self.report.effort, &mut self.report.model]
            .into_iter()
            .flatten()
            .find(|part| {
                matches!(
                    part.standing,
                    SwitchStanding::Asked | SwitchStanding::Unanswered
                )
            })
    }

    fn settle_model(&mut self, standing: SwitchStanding) {
        let is_failure = standing.is_failure();
        if let Some(model) = &mut self.report.model {
            model.standing = standing;
        }
        // It was chosen for that model.
        if is_failure
            && let Some(effort) = &mut self.report.effort
            && effort.standing.is_open()
        {
            effort.standing = SwitchStanding::LeftOut;
        }
    }

    fn settle_effort(&mut self, standing: SwitchStanding) {
        if let Some(effort) = &mut self.report.effort {
            effort.standing = standing;
        }
    }

    fn unanswered(&mut self) {
        let is_asked = |part: &Option<SwitchPart>| {
            part.as_ref()
                .is_some_and(|part| part.standing == SwitchStanding::Asked)
        };
        if is_asked(&self.report.model) {
            self.settle_model(SwitchStanding::Unanswered);
        } else if is_asked(&self.report.effort) {
            self.settle_effort(SwitchStanding::Unanswered);
        }
    }

    /// The `claude` that was asked is gone: the one that comes is asked again.
    pub(super) fn ask_again(&mut self) {
        self.request = None;
        for part in [&mut self.report.model, &mut self.report.effort]
            .into_iter()
            .flatten()
        {
            if part.standing == SwitchStanding::Asked {
                part.standing = SwitchStanding::Waiting;
            }
        }
    }

    /// What had yet to go is void.
    fn overridden(&mut self) {
        for part in [&mut self.report.model, &mut self.report.effort]
            .into_iter()
            .flatten()
        {
            if part.standing == SwitchStanding::Waiting {
                part.standing = SwitchStanding::Overridden;
            }
        }
    }
}

/// A typed command that chooses a model or an effort; without a word after it, it only opens the
/// CLI's menu.
pub(super) fn is_choice(command: &str) -> bool {
    let mut words = command.split_whitespace();
    matches!(words.next(), Some("/model" | "/effort")) && words.next().is_some()
}

impl Conversation {
    /// `Input::SwitchWhenIdle`.
    pub(super) fn want_switch(&mut self, wanted: WantedSwitch) -> CommandOutcome {
        if self.is_ended() {
            return Err(CommandRefused::Ended);
        }
        let is_listed = |model: &str| self.controls.may_list(model);
        let is_missing = wanted.is_from_menu && !wanted.model.as_deref().is_none_or(is_listed);
        self.wanted.ask(wanted);
        if is_missing {
            self.wanted.settle_model(SwitchStanding::NotOffered);
        }
        self.judge_switch();
        Ok(ChatCommandResult::Done)
    }

    /// What the last switch asked for came to; none when none was.
    pub fn switch_report(&self) -> Option<&SwitchReport> {
        if let Some(successor) = &self.successor {
            return successor.switch_report();
        }
        let report = &self.wanted.report;
        (report.model.is_some() || report.effort.is_some()).then_some(report)
    }

    /// The last switch asked for, while it waits, or where it came to nothing and what it asked
    /// for is not so by now either.
    pub fn unmet_switch(&self) -> Option<&SwitchReport> {
        if let Some(successor) = &self.successor {
            return successor.unmet_switch();
        }
        let (report, controls) = (&self.wanted.report, &self.controls);
        let is_effort = |level: &str| controls.effort.as_deref() == Some(level);
        let model = report.model.as_ref();
        let effort = report.effort.as_ref();
        let is_met = model.is_none_or(|part| part.is_met(|model| controls.runs_on(model)))
            && effort.is_none_or(|part| part.is_met(is_effort));
        (!is_met).then_some(report)
    }

    /// Whether the next turn is known to run on something else than `wanted`: neither does the
    /// session run on it, nor was it started on it, nor is a switch to it on its way.
    pub fn differs_from(&self, wanted: &WantedSwitch) -> bool {
        if let Some(successor) = &self.successor {
            return successor.differs_from(wanted);
        }
        let (report, controls) = (&self.wanted.report, &self.controls);
        let is_other_model = |model: &str| {
            let next = coming(&report.model);
            if next.is_none() && controls.model.is_some() {
                return !controls.runs_on(model);
            }
            let next = next.or(self.launched_model.as_deref());
            next.is_some_and(|next| !controls.is_same_model(next, model))
        };
        let is_other_effort = |level: &str| {
            let now = controls
                .effort
                .as_deref()
                .or(self.launched_effort.as_deref());
            coming(&report.effort)
                .or(now)
                .is_some_and(|next| next != level)
        };
        wanted.model.as_deref().is_some_and(is_other_model)
            || wanted.effort.as_deref().is_some_and(is_other_effort)
    }

    /// What to ask another conversation for, so that it runs on what this one does.
    pub fn own_choice(&self) -> WantedSwitch {
        if let Some(successor) = &self.successor {
            return successor.own_choice();
        }
        if self.controls.model.is_some() || self.controls.model_switch.is_some() {
            return self.controls.own_choice();
        }
        let model = self.launched_model.clone();
        WantedSwitch {
            is_from_menu: model
                .as_deref()
                .is_some_and(|model| self.controls.lists(model)),
            model,
            effort: self.launched_effort.clone(),
        }
    }

    /// The switch is over in a moment: it waits for no turn, for no start and for nobody.
    pub fn is_switch_under_way(&self) -> bool {
        match &self.successor {
            Some(successor) => successor.is_switch_under_way(),
            None => {
                self.wanted.is_open()
                    && self.is_active()
                    && self.relaunch.is_none()
                    && !self.is_busy()
                    // The CLI may put its own question about a switch that has gone.
                    && (self.wanted.is_asked() || !self.is_asking())
            }
        }
    }

    /// What to keep for a restart: a switch that has yet to come into force, or that failed while
    /// whoever asked has yet to hear of it.
    pub fn switch_to_keep(&self) -> Option<&SwitchReport> {
        if let Some(successor) = &self.successor {
            return successor.switch_to_keep();
        }
        let wanted = &self.wanted;
        let is_left = wanted.is_open() || (!wanted.is_told && wanted.report.has_failed());
        is_left.then_some(&wanted.report)
    }

    /// Goes on with the switch a restart kept, before this conversation's `claude` is there.
    pub fn take_up_switch(&mut self, kept: SwitchReport) {
        self.wanted.report = kept;
        self.wanted.ask_again();
    }

    /// Whoever asked was told what the report says now.
    pub fn note_switch_told(&mut self) {
        match &mut self.successor {
            Some(successor) => successor.note_switch_told(),
            None => self.wanted.is_told = true,
        }
    }

    /// The switch as it failed after whoever asked was told that it waits; once.
    pub fn take_failed_switch(&mut self) -> Option<SwitchReport> {
        if let Some(successor) = &mut self.successor {
            return successor.take_failed_switch();
        }
        let wanted = &mut self.wanted;
        if wanted.is_told || wanted.is_open() || !wanted.report.has_failed() {
            return None;
        }
        wanted.is_told = true;
        Some(wanted.report.clone())
    }

    /// The next turn is to run on what was asked for: nothing starts one before it is.
    pub(super) fn is_switch_first(&self) -> bool {
        self.wanted.is_open() && !self.turn.is_running
    }

    /// Whether what is sent now goes after the switch. A choice does so only where the CLI has
    /// the switch already: what had yet to go of it is void once the choice is taken.
    pub(super) fn goes_after_switch(&self, is_choice: bool) -> bool {
        self.is_switch_first() && (!is_choice || self.wanted.is_asked())
    }

    /// Something was chosen here: what of the switch had yet to go is void.
    pub(super) fn chosen_here(&mut self) {
        self.wanted.overridden();
    }

    /// A viewer's own switch of the model or the effort, once it was taken.
    pub(super) fn chosen_by(&mut self, outcome: CommandOutcome) -> CommandOutcome {
        if outcome.is_ok() {
            self.chosen_here();
        }
        outcome
    }

    /// Nothing runs, goes in or is asked, and no other switch is on its way.
    fn is_free_to_switch(&self) -> bool {
        let controls = &self.controls;
        self.is_active()
            && self.relaunch.is_none()
            && !self.is_busy()
            && !self.reach.is_looking()
            && !self.is_asking()
            && controls.mode_switch.is_none()
            && controls.model_switch.is_none()
            && controls.effort_switch.is_none()
            && self.switches.fast.is_none()
    }

    /// Settles what the CLI need not be asked about: what is so already, and what the list of
    /// models or fast mode rules out. A switch on its way may change either.
    fn judge_switch(&mut self) {
        let controls = &self.controls;
        if controls.model_switch.is_some() || controls.effort_switch.is_some() {
            return;
        }
        if let Some(model) = waiting(&self.wanted.report.model) {
            if controls.runs_on(model) {
                self.wanted.settle_model(SwitchStanding::Already);
            } else if self.desktop.modes.is_fast == Some(true) && controls.lacks_fast(model) {
                self.wanted.settle_model(SwitchStanding::NoFast);
            }
        }
        let report = &self.wanted.report;
        let Some(effort) = waiting(&report.effort) else {
            return;
        };
        let model = report.model.as_ref();
        let ahead = model.filter(|model| model.standing == SwitchStanding::Waiting);
        if !controls.takes_effort(ahead.map(|model| model.value.as_str()), effort) {
            self.wanted.settle_effort(SwitchStanding::NotOffered);
        } else if model.is_none_or(|model| model.standing == SwitchStanding::Already)
            && controls.effort.as_deref() == Some(effort)
        {
            self.wanted.settle_effort(SwitchStanding::Already);
        }
    }

    /// Goes on with the switch where nothing is in its way any more; after every input.
    pub(super) fn go_on_switching(&mut self) {
        if !self.wanted.is_open() || self.wanted.is_resting || !self.is_free_to_switch() {
            return;
        }
        self.judge_switch();
        let report = &self.wanted.report;
        if let Some(model) = waiting(&report.model).map(str::to_owned) {
            let name = self.wanted.full_name.clone().unwrap_or(model);
            let standing = standing_of(&self.set_model(&name));
            self.wanted.settle_model(standing);
        } else if let Some(effort) = waiting(&report.effort).map(str::to_owned) {
            let standing = standing_of(&self.set_effort(&effort));
            self.wanted.settle_effort(standing);
        } else {
            return;
        }
        let controls = &self.controls;
        let sent = controls.model_switch.as_ref();
        let sent = sent.or(controls.effort_switch.as_ref());
        self.wanted.request = sent.map(|sent| sent.request_id.clone());
    }

    /// The CLI's answer to a switch of the model, also one that comes late.
    pub(super) fn switch_model_answered(
        &mut self,
        request_id: &str,
        model: Option<&str>,
        is_taken: bool,
        text: &str,
    ) {
        let controls = &self.controls;
        let has_full_name = self.wanted.full_name.is_some();
        let Some(part) = self.wanted.answered(request_id) else {
            return;
        };
        let is_in_force = model.is_some_and(|model| controls.is_model_of(model, &part.value));
        // A name no list explains may stand for the model that ran already.
        if is_in_force || (is_taken && !controls.is_explained(&part.value)) {
            self.wanted.settle_model(SwitchStanding::Done);
            return;
        }
        // One that was given up may have been followed by a choice of the person's.
        let may_go_again = is_taken && !has_full_name && part.standing == SwitchStanding::Asked;
        let full_name = controls.full_name(&part.value).filter(|_| may_go_again);
        if full_name.is_some() {
            part.standing = SwitchStanding::Waiting;
            self.wanted.full_name = full_name;
            return;
        }
        self.wanted.settle_model(refused(text));
    }

    pub(super) fn switch_effort_answered(
        &mut self,
        request_id: &str,
        level: Option<&str>,
        text: &str,
    ) {
        let Some(part) = self.wanted.answered(request_id) else {
            return;
        };
        let standing = if level == Some(part.value.as_str()) {
            SwitchStanding::Done
        } else {
            refused(text)
        };
        self.wanted.settle_effort(standing);
    }

    /// The CLI has yet to answer what went last, also where a newer word took its place since.
    fn is_switch_out(&self) -> bool {
        let sent = self.wanted.request.as_deref();
        sent.is_some_and(|sent| self.controls.is_out(sent))
    }

    /// No answer to `request` came in time. Whether to go on waiting: a turn began before the CLI
    /// came to the switch, which it does once that is over.
    pub(super) fn waits_on_for_switch(&mut self, request: &str) -> bool {
        if self.wanted.request.as_deref() != Some(request) {
            return false;
        }
        if self.is_busy() {
            return true;
        }
        self.wanted.unanswered();
        false
    }

    /// A turn ended: what the CLI queued itself goes first.
    pub(super) fn rest_before_switch(&mut self) {
        if self.is_switch_out() {
            // It was asked as the turn began, and the CLI only now comes to it.
            self.wait_for_switch_again();
        } else if self.wanted.is_open() {
            self.wanted.is_resting = true;
            self.start_timer(Purpose::SwitchRest, REST_MS);
        }
    }

    /// The CLI's own queue had its moment. The switch goes on after every input, this one too.
    pub(super) fn switch_rested(&mut self) {
        self.wanted.is_resting = false;
    }
}

/// Nothing is in the way of a switch that goes: one turned down all the same holds up nobody.
fn standing_of(outcome: &CommandOutcome) -> SwitchStanding {
    match outcome {
        Ok(_) => SwitchStanding::Asked,
        Err(CommandRefused::NotOffered) => SwitchStanding::NotOffered,
        Err(_) => SwitchStanding::Refused { reason: None },
    }
}

fn refused(text: &str) -> SwitchStanding {
    let words = text.trim();
    SwitchStanding::Refused {
        reason: (!words.is_empty()).then(|| words.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_choice_from_a_command_that_opens_a_menu() {
        for typed in ["/model opus", "/effort  high", "/model claude-opus-5-6[1m]"] {
            assert!(is_choice(typed), "{typed}");
        }
        for typed in [
            "/model",
            "/effort ",
            "/models opus",
            "/compact now",
            "model opus",
        ] {
            assert!(!is_choice(typed), "{typed}");
        }
    }

    #[test]
    fn a_newer_word_takes_the_place_of_the_same_part_alone() {
        let asked = |model: Option<&str>, effort: Option<&str>| WantedSwitch {
            model: model.map(str::to_owned),
            effort: effort.map(str::to_owned),
            is_from_menu: true,
        };
        let values = |wanted: &Wanted| {
            let value = |part: &Option<SwitchPart>| part.as_ref().map(|part| part.value.clone());
            (value(&wanted.report.model), value(&wanted.report.effort))
        };
        let mut wanted = Wanted::default();
        wanted.ask(asked(Some("opus"), Some("low")));
        wanted.ask(asked(None, Some("xhigh")));
        assert_eq!(
            values(&wanted),
            (Some("opus".to_owned()), Some("xhigh".to_owned()))
        );
        // An effort goes after the model, also after one that came later.
        wanted.settle_model(SwitchStanding::Done);
        wanted.settle_effort(SwitchStanding::Asked);
        wanted.ask(asked(Some("fable"), None));
        assert_eq!(
            values(&wanted),
            (Some("fable".to_owned()), Some("xhigh".to_owned()))
        );
        assert!(!wanted.is_asked());
        // One that is over leaves nothing of itself.
        wanted.settle_model(SwitchStanding::Done);
        wanted.settle_effort(SwitchStanding::Done);
        wanted.ask(asked(Some("sonnet"), None));
        assert_eq!(values(&wanted), (Some("sonnet".to_owned()), None));
    }
}
