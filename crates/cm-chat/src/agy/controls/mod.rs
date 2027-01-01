//! The mode, the model and the effort a conversation goes on with, and those of the turn that
//! runs. `agy` takes each by a request of its own and answers it; what it is told in the middle of
//! a turn holds from the next message on. So they are told between turns, one after the other, and
//! no message goes before all of them stand as they were chosen.

mod models;
mod modes;
#[cfg(test)]
mod tests;
mod wanted;

use cm_chat_proto::{ChatControls, ModelChoice, PermissionModeId, Switching};
use serde_json::Value;

use super::ours::{self, Asked};
use super::wire::{Refused, Update, text};
use crate::conversation::{CommandRefused, SwitchReport, SwitchStanding, WantedSwitch};

use models::{Offered, current};
use wanted::Wanted;

const MODEL: &str = "model";
const EFFORT: &str = "thought_level";
const MODE: &str = "mode";
/// How often `agy` is told the same before a message goes: it may always answer that it took it
/// and be on something else.
const MAX_TOLD: u8 = 2;

/// What the next message is to go with, as far as somebody chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Choice {
    mode: PermissionModeId,
    model: Option<String>,
    effort: Option<String>,
}

/// What `agy` has the conversation on.
#[derive(Debug, Clone, Default)]
struct Told {
    /// In its own word.
    mode: String,
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Setting {
    Mode(PermissionModeId),
    Model(String),
    Effort(String),
}

/// How often each was told since the last message.
#[derive(Debug, Clone, Copy, Default)]
struct Tries {
    mode: u8,
    model: u8,
    effort: u8,
}

/// What `agy` would not be set to, in its own words; none where it took it and is on another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Turned {
    /// Nothing may go now: it would do more than it was given leave to.
    Mode(String),
    /// It goes on with what it had.
    Model(String),
    Effort(String),
}

/// The person's choice to plan, once nothing keeps the model from changing files any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GaveWay {
    No,
    /// The person did not say since how it goes on: nothing goes by itself.
    Unheard,
    /// They sent something all the same.
    Heard,
}

#[derive(Debug, Clone)]
pub(crate) struct Controls {
    offered: Offered,
    /// All that `agy` has.
    modes: Vec<PermissionModeId>,
    /// Something keeps the model from changing files while it plans.
    has_plans: bool,
    gave_way: GaveWay,
    chosen: Choice,
    told: Told,
    /// Left to itself a conversation may be in a mode that asks nobody: it was told one.
    has_stated_mode: bool,
    /// What it was asked last and did not answer yet.
    asked: Option<Setting>,
    tries: Tries,
    /// What the turn that runs went with.
    turn: Option<Choice>,
    wanted: Wanted,
}

impl Controls {
    pub(crate) fn new(
        mode: Option<PermissionModeId>,
        model: Option<String>,
        effort: Option<String>,
        models: Vec<ModelChoice>,
    ) -> Self {
        let named = |word: Option<String>| word.filter(|word| !word.is_empty());
        Self {
            offered: Offered::new(models),
            modes: modes::offered(&Value::Null),
            has_plans: true,
            gave_way: GaveWay::No,
            chosen: Choice {
                mode: mode.map_or(PermissionModeId::Default, modes::or_strictest),
                model: named(model),
                effort: named(effort),
            },
            told: Told::default(),
            has_stated_mode: false,
            asked: None,
            tries: Tries::default(),
            turn: None,
            wanted: Wanted::default(),
        }
    }

    /// The program is another one, or none.
    pub(crate) fn link_lost(&mut self) {
        self.has_stated_mode = false;
        self.asked = None;
        self.may_tell_again();
    }

    /// A message went, or a viewer wants something: what did not take may by now.
    pub(crate) fn may_tell_again(&mut self) {
        self.tries = Tries::default();
    }

    /// `agy` opened the conversation: what it offers and has it on. Whether the offer is news.
    pub(crate) fn on_opened(&mut self, opened: &Value) -> bool {
        let offered = Offered::read(opened);
        let is_news = offered.as_ref().is_some_and(|new| *new != self.offered);
        if let Some(offered) = offered {
            self.offered = offered;
        }
        self.offer(modes::offered(opened));
        self.has_stated_mode = false;
        self.asked = None;
        self.on_options(opened);
        if let Some(mode) = opened
            .get("modes")
            .and_then(|modes| text(modes, "currentModeId"))
        {
            mode.clone_into(&mut self.told.mode);
        }
        self.fit_effort();
        is_news
    }

    /// Whether the mode to plan in may be offered, from now on.
    pub(crate) fn plans(&mut self, has_plans: bool) {
        self.has_plans = has_plans;
        self.fit_mode();
    }

    fn offer(&mut self, modes: Vec<PermissionModeId>) {
        self.modes = modes;
        self.fit_mode();
    }

    /// One that was chosen and is not on offer any more, as with another account, gives way. The
    /// one to plan in comes back with what keeps the model from changing files.
    fn fit_mode(&mut self) {
        let modes = self.modes_on_offer();
        if !modes.contains(&self.chosen.mode) {
            self.gave_way = if !self.has_plans && self.plans_next() {
                GaveWay::Unheard
            } else {
                GaveWay::No
            };
            self.chosen.mode = PermissionModeId::Default;
        }
        if self.gave_way != GaveWay::No && modes.contains(&PermissionModeId::Plan) {
            self.gave_way = GaveWay::No;
            self.chosen.mode = PermissionModeId::Plan;
        }
    }

    fn modes_on_offer(&self) -> Vec<PermissionModeId> {
        let is_on_offer =
            |mode: &PermissionModeId| self.has_plans || *mode != PermissionModeId::Plan;
        self.modes.iter().copied().filter(is_on_offer).collect()
    }

    /// Whether the person's choice is to plan, though nothing would guard that now.
    pub(crate) fn has_given_way(&self) -> bool {
        self.gave_way != GaveWay::No
    }

    /// The same, and they did not say since how it goes on.
    pub(crate) fn is_unheard(&self) -> bool {
        self.gave_way == GaveWay::Unheard
    }

    /// The person was told of it and sends something, `is_given`; or that did not go after all.
    /// Where `agy` would not leave the mode to plan in, it is asked once more with their word.
    pub(crate) fn note_word(&mut self, is_given: bool) {
        if is_given && self.has_given_way() && self.plans_next() {
            self.chosen.mode = PermissionModeId::Default;
            self.may_tell_again();
        }
        self.gave_way = match self.gave_way {
            GaveWay::No => GaveWay::No,
            _ if is_given => GaveWay::Heard,
            _ => GaveWay::Unheard,
        };
    }

    pub(crate) fn models(&self) -> &[ModelChoice] {
        self.offered.models()
    }

    /// The model it runs on where nobody chose one.
    pub(crate) fn told_model(&self) -> Option<&str> {
        self.told.model.as_deref()
    }

    pub(crate) fn told_effort(&self) -> Option<&str> {
        self.told.effort.as_deref()
    }

    /// `configOptions`, wherever they stand.
    fn on_options(&mut self, options: &Value) {
        if let Some(model) = current(options, MODEL) {
            self.told.model = Some(model.to_owned());
            self.offered.note_efforts(model, options);
        }
        if let Some(effort) = current(options, EFFORT) {
            self.told.effort = Some(effort.to_owned());
        }
        if let Some(mode) = current(options, MODE) {
            mode.clone_into(&mut self.told.mode);
        }
    }

    /// `agy` says that it is on something else. A model or an effort that nobody here asked for was
    /// chosen in the conversation, by a command of `agy`'s own; a mode is never taken over so: the
    /// person's is told once more before their next message.
    pub(crate) fn on_update(&mut self, update: Update<'_>) {
        match update {
            Update::Mode(mode) => mode.clone_into(&mut self.told.mode),
            Update::Options(options) => {
                let before = self.told.clone();
                self.on_options(options);
                if self.asked.is_some() {
                    return;
                }
                if self.told.model != before.model {
                    self.chosen.model.clone_from(&self.told.model);
                    self.wanted.settle(&SwitchStanding::Overridden);
                }
                if self.told.effort != before.effort {
                    self.chosen.effort.clone_from(&self.told.effort);
                }
            }
            _ => {}
        }
    }

    /// The next thing `agy` has to be told; none where all stands as it was chosen, or while it
    /// has yet to answer the one before.
    pub(crate) fn next_request(&mut self, session: &str) -> Option<Asked> {
        if self.asked.is_some() {
            return None;
        }
        let mut unsettled = self.unsettled(session);
        while let Some((setting, _)) = &unsettled {
            let tries = match setting {
                Setting::Mode(_) => &mut self.tries.mode,
                Setting::Model(_) => &mut self.tries.model,
                Setting::Effort(_) => &mut self.tries.effort,
            };
            if *tries < MAX_TOLD {
                *tries += 1;
                break;
            }
            match setting {
                Setting::Mode(_) => return None,
                Setting::Model(_) => self.chosen.model.clone_from(&self.told.model),
                Setting::Effort(_) => self.chosen.effort.clone_from(&self.told.effort),
            }
            unsettled = self.unsettled(session);
        }
        let (setting, asked) = unsettled?;
        self.asked = Some(setting);
        Some(asked)
    }

    /// `agy` was told the mode often enough, and is on another one still. Said once.
    pub(crate) fn takes_no_mode(&mut self) -> bool {
        let is_told = self.asked.is_none() && self.tries.mode == MAX_TOLD;
        let is_other = is_told && matches!(self.unsettled(""), Some((Setting::Mode(_), _)));
        self.tries.mode += u8::from(is_other);
        is_other
    }

    fn unsettled(&self, session: &str) -> Option<(Setting, Asked)> {
        let chosen = &self.chosen;
        let word = modes::word_of(chosen.mode);
        if !self.has_stated_mode || self.told.mode != word {
            let asked = ours::set_mode(session, word);
            return Some((Setting::Mode(chosen.mode), asked));
        }
        let differs = |chosen: &Option<String>, told: &Option<String>| {
            chosen.clone().filter(|_| chosen != told)
        };
        if let Some(model) = differs(&chosen.model, &self.told.model) {
            let asked = ours::set_option(session, MODEL, &model);
            return Some((Setting::Model(model), asked));
        }
        let effort = differs(&chosen.effort, &self.told.effort)?;
        let asked = ours::set_option(session, EFFORT, &effort);
        Some((Setting::Effort(effort), asked))
    }

    /// The conversation is on what was chosen, as far as `agy` was asked.
    pub(crate) fn is_settled(&self) -> bool {
        self.asked.is_none() && self.unsettled("").is_none()
    }

    /// The answer to [`Self::next_request`].
    pub(crate) fn on_answer(&mut self, outcome: Result<&Value, Refused<'_>>) -> Option<Turned> {
        let setting = self.asked.take()?;
        let refused = match outcome {
            Ok(answer) => {
                match &setting {
                    Setting::Mode(mode) => {
                        self.has_stated_mode = true;
                        modes::word_of(*mode).clone_into(&mut self.told.mode);
                    }
                    Setting::Model(model) => self.told.model = Some(model.clone()),
                    Setting::Effort(effort) => self.told.effort = Some(effort.clone()),
                }
                self.on_options(answer);
                return self.on_taken(setting);
            }
            Err(refused) => refused.message.to_owned(),
        };
        let standing = SwitchStanding::Refused {
            reason: Some(refused.clone()).filter(|why| !why.is_empty()),
        };
        Some(match setting {
            Setting::Mode(_) => Turned::Mode(refused),
            Setting::Model(model) => {
                if self.chosen.model.as_ref() == Some(&model) {
                    self.chosen.model = None;
                    self.fit_effort();
                }
                self.wanted.settle_model(standing);
                Turned::Model(refused)
            }
            Setting::Effort(effort) => {
                if self.chosen.effort.as_ref() == Some(&effort) {
                    self.chosen.effort = None;
                }
                self.wanted.settle_effort(standing);
                Turned::Effort(refused)
            }
        })
    }

    /// `agy` took `setting`, and says what it is on now: that counts, whatever it was told.
    fn on_taken(&mut self, setting: Setting) -> Option<Turned> {
        let elsewhere = SwitchStanding::Refused { reason: None };
        match setting {
            Setting::Mode(_) => None,
            Setting::Model(model) => {
                let told = self.told.model.clone();
                let is_it = told.as_ref() == Some(&model);
                // Its lists have a model with its effort as one name too.
                let both = told.as_ref().zip(self.told.effort.as_ref());
                let is_both =
                    both.is_some_and(|(told, effort)| model == format!("{told}-{effort}"));
                if !is_it && self.chosen.model.as_ref() == Some(&model) {
                    self.chosen.model = told;
                    if is_both {
                        self.chosen.effort.clone_from(&self.told.effort);
                    }
                }
                self.fit_effort();
                let is_taken = is_it || is_both;
                self.wanted.settle_model(if is_taken {
                    SwitchStanding::Done
                } else {
                    elsewhere
                });
                (!is_taken).then(|| Turned::Model(String::new()))
            }
            Setting::Effort(effort) => {
                let is_it = self.told.effort.as_ref() == Some(&effort);
                if !is_it && self.chosen.effort.as_ref() == Some(&effort) {
                    self.chosen.effort.clone_from(&self.told.effort);
                }
                self.wanted.settle_effort(if is_it {
                    SwitchStanding::Done
                } else {
                    elsewhere
                });
                (!is_it).then(|| Turned::Effort(String::new()))
            }
        }
    }

    /// The mode what waits is to go in was turned down: it goes back to the one `agy` is in, where
    /// this app knows that by a name.
    pub(crate) fn give_up_mode(&mut self) {
        let mode = modes::named(&self.told.mode);
        self.chosen.mode = mode.unwrap_or(PermissionModeId::Default);
    }

    /// The mode `agy` was asked for and did not answer yet.
    pub(crate) fn asked_mode(&self) -> Option<PermissionModeId> {
        match self.asked {
            Some(Setting::Mode(mode)) => Some(mode),
            _ => None,
        }
    }

    /// `agy` is in `mode` after all, which it was given up for as it said nothing. To plan is the
    /// person's choice still; any other one gives way to what they were told since.
    pub(crate) fn took_late(&mut self, mode: PermissionModeId) {
        let given_up = modes::named(&self.told.mode).unwrap_or(PermissionModeId::Default);
        let is_theirs = mode == PermissionModeId::Plan && self.chosen.mode == given_up;
        modes::word_of(mode).clone_into(&mut self.told.mode);
        if is_theirs && !self.has_given_way() {
            self.chosen.mode = mode;
            self.fit_mode();
        }
    }

    /// `agy` is not in the mode it was taken to be in: it is told that before the next message.
    pub(crate) fn tell_mode_again(&mut self) {
        self.has_stated_mode = false;
    }

    /// Whether a turn that runs, or the next one, plans.
    pub(crate) fn is_planning(&self) -> bool {
        let now = self.turn.as_ref().unwrap_or(&self.chosen);
        now.mode == PermissionModeId::Plan
    }

    /// Whether a turn that runs, or the next one, asks nobody.
    pub(crate) fn asks_nobody(&self) -> bool {
        let now = self.turn.as_ref().unwrap_or(&self.chosen);
        now.mode == PermissionModeId::Bypass
    }

    /// Whether the next message is for a plan, whatever runs now.
    pub(crate) fn plans_next(&self) -> bool {
        self.chosen.mode == PermissionModeId::Plan
    }

    /// A message of ours goes: the turn that comes of it runs on what was chosen.
    pub(crate) fn turn_started(&mut self) {
        self.may_tell_again();
        self.turn = Some(self.next());
    }

    /// The model of the turn that runs, or of the next one.
    pub(crate) fn running_model(&self) -> Option<String> {
        let now = self.turn.as_ref().and_then(|turn| turn.model.clone());
        now.or_else(|| self.next().model)
    }

    /// No turn runs any more: what was chosen meanwhile is what the next message goes with.
    pub(crate) fn turn_ended(&mut self) {
        self.turn = None;
        // Another list may have come since whoever asked was told that the switch waits.
        if self.rule_out() {
            self.wanted.note_late_failure();
        }
        self.bring_in();
    }

    pub(crate) fn set_mode(&mut self, mode: PermissionModeId) -> Result<(), CommandRefused> {
        if !self.modes_on_offer().contains(&mode) {
            return Err(CommandRefused::NotOffered);
        }
        self.gave_way = GaveWay::No;
        self.chosen.mode = mode;
        Ok(())
    }

    pub(crate) fn set_model(&mut self, model: &str) -> Result<(), CommandRefused> {
        if model.is_empty() || !self.offered.may_have(model) {
            return Err(CommandRefused::NotOffered);
        }
        self.wanted.settle(&SwitchStanding::Overridden);
        self.choose_model(model.to_owned());
        Ok(())
    }

    pub(crate) fn set_effort(&mut self, level: &str) -> Result<(), CommandRefused> {
        let model = self.next().model;
        let is_taken = |model: String| self.offered.takes(&model, level);
        if level.is_empty() || !model.is_none_or(is_taken) {
            return Err(CommandRefused::NotOffered);
        }
        self.wanted.settle(&SwitchStanding::Overridden);
        self.chosen.effort = Some(level.to_owned());
        Ok(())
    }

    /// An effort that goes on is kept for the new model.
    fn choose_model(&mut self, model: String) {
        if self.chosen.effort.is_none() {
            self.chosen.effort.clone_from(&self.told.effort);
        }
        self.chosen.model = Some(model);
        self.fit_effort();
    }

    /// An effort the model does not take gives way to the nearest it does.
    fn fit_effort(&mut self) {
        let model = self.chosen.model.as_ref().or(self.told.model.as_ref());
        let Some((model, level)) = model.zip(self.chosen.effort.as_ref()) else {
            return;
        };
        if !self.offered.takes(model, level) {
            self.chosen.effort = self.offered.nearest(model, level);
        }
    }

    /// What the next message goes with, all of it as far as it is known; a switch that waits for
    /// the turn's end is in force then.
    fn next(&self) -> Choice {
        let mut next = self.clone();
        if let Some(model) = self.wanted.model() {
            next.choose_model(model.to_owned());
        }
        if let Some(level) = self.wanted.effort() {
            next.chosen.effort = Some(level.to_owned());
        }
        Choice {
            mode: next.chosen.mode,
            model: next.chosen.model.or(next.told.model),
            effort: next.chosen.effort.or(next.told.effort),
        }
    }

    pub(crate) fn view(&self) -> ChatControls {
        let next = self.next();
        let now = self.turn.as_ref().unwrap_or(&next);
        let efforts = next
            .model
            .as_deref()
            .and_then(|model| self.offered.efforts(model));
        let picked = self.chosen.model.is_some().then(|| now.model.clone());
        ChatControls {
            mode: Some(now.mode),
            modes: self.modes_on_offer(),
            model: now.model.clone(),
            models: self.offered.models().to_vec(),
            effort: now.effort.clone(),
            efforts: efforts.unwrap_or_default().to_vec(),
            switching: self.turn.as_ref().and_then(|turn| switching(turn, &next)),
            picked_model: picked.flatten(),
            model_options: Vec::new(),
        }
    }

    /// `SwitchWhenIdle`.
    pub(crate) fn want(&mut self, wanted: WantedSwitch) {
        self.wanted.ask(wanted);
        self.rule_out();
        self.note_already();
        if self.turn.is_none() {
            self.bring_in();
        }
    }

    /// What waited is what `agy` is told next.
    fn bring_in(&mut self) {
        if let Some(model) = self.wanted.model().map(str::to_owned) {
            self.choose_model(model);
        }
        if let Some(level) = self.wanted.effort() {
            self.chosen.effort = Some(level.to_owned());
        }
        self.wanted.note_asked();
        self.note_told();
    }

    /// Turns down what of a switch that waits the list rules out; whether there was any.
    fn rule_out(&mut self) -> bool {
        let is_missing = self
            .wanted
            .listed_model()
            .is_some_and(|model| !self.offered.may_have(model));
        if is_missing {
            self.wanted.settle_model(SwitchStanding::NotOffered);
        }
        let own = self.next().model;
        let is_untaken = own
            .zip(self.wanted.effort())
            .is_some_and(|(model, level)| !self.offered.takes(&model, level));
        if is_untaken {
            self.wanted.settle_effort(SwitchStanding::NotOffered);
        }
        is_missing || is_untaken
    }

    /// Settles what is so already, in the turn that runs too.
    fn note_already(&mut self) {
        let own = Choice {
            mode: self.chosen.mode,
            model: self.chosen.model.clone().or(self.told.model.clone()),
            effort: self.chosen.effort.clone().or(self.told.effort.clone()),
        };
        let runs = [Some(&own), self.turn.as_ref()];
        let is_all = |is_it: &dyn Fn(&Choice) -> bool| runs.iter().flatten().all(|run| is_it(run));
        let is_model_so = self
            .wanted
            .model()
            .is_some_and(|model| is_all(&|run| run.model.as_deref() == Some(model)));
        let is_effort_so = self
            .wanted
            .effort()
            .is_some_and(|level| is_all(&|run| run.effort.as_deref() == Some(level)));
        if is_model_so {
            self.wanted.settle_model(SwitchStanding::Already);
        }
        // One for a model that is yet to come goes with it.
        if is_effort_so && self.wanted.model().is_none() {
            self.wanted.settle_effort(SwitchStanding::Already);
        }
    }

    /// Of what was to be told `agy` has some already.
    fn note_told(&mut self) {
        if self.chosen.model == self.told.model {
            self.wanted.settle_model(SwitchStanding::Done);
            if self.chosen.effort == self.told.effort {
                self.wanted.settle_effort(SwitchStanding::Done);
            }
        }
    }

    pub(crate) fn own_choice(&self) -> WantedSwitch {
        let next = self.next();
        let is_listed = |model: &String| self.offered.row(model).is_some();
        WantedSwitch {
            is_from_menu: next.model.as_ref().is_some_and(is_listed),
            model: next.model,
            effort: next.effort,
        }
    }

    pub(crate) fn differs_from(&self, wanted: &WantedSwitch) -> bool {
        let next = self.next();
        let differs = |own: &Option<String>, wanted: &Option<String>| {
            let both = own.as_ref().zip(wanted.as_ref());
            both.is_some_and(|(own, wanted)| own != wanted)
        };
        differs(&next.model, &wanted.model) || differs(&next.effort, &wanted.effort)
    }

    pub(crate) fn switch_report(&self) -> Option<&SwitchReport> {
        self.wanted.report()
    }

    pub(crate) fn unmet_switch(&self) -> Option<&SwitchReport> {
        let next = self.next();
        self.wanted.unmet(
            |model| next.model.as_deref() == Some(model),
            |level| next.effort.as_deref() == Some(level),
        )
    }

    pub(crate) fn take_failed_switch(&mut self) -> Option<SwitchReport> {
        self.wanted.take_late_failure()
    }
}

/// What of `next` the turn that runs does not run on.
fn switching(now: &Choice, next: &Choice) -> Option<Switching> {
    let differs =
        |now: &Option<String>, next: &Option<String>| next.clone().filter(|_| now != next);
    let switching = Switching {
        mode: (next.mode != now.mode).then_some(next.mode),
        model: differs(&now.model, &next.model),
        effort: differs(&now.effort, &next.effort),
    };
    (switching != Switching::default()).then_some(switching)
}
