//! The way to the program: opening the conversation over it, step by step, and the facts of the
//! processes around it.

use std::collections::BTreeMap;

use cm_chat_proto::{
    ChatEndReason, ChatEventBody, ChatRef, ItemBody, PermissionModeId, ProviderTrouble,
    WorktreeChange, notice,
};
use serde_json::Value;

use super::stop::Why;
use super::timers::Purpose;
use super::turns::How;
use super::{AgyConversation, Phase, names_of};
use crate::agy::controls::Turned;
use crate::agy::failure::Failure;
use crate::agy::ours::{self, Asked, Place};
use crate::agy::past::reader::Reader;
use crate::agy::rows::item_of;
use crate::agy::wire::{Refused, step_number, text};
use crate::agy::{AgyFact, AgyNews, AgyRefusal, AgyRequest, AgyStart, BEGINNING};
use crate::conversation::items::Entry;

/// It starts the servers it is given before it answers.
const OPEN_WAIT_MS: u64 = 120_000;
/// `agy` sets a mode or a model in a few thousandths of a second.
const SETTING_MS: u64 = 30_000;
/// The relay gives a look five seconds.
const LOOK_MS: u64 = 10_000;
/// The person switched this app's own plugin off, or the project leaves it out.
const PLUGIN_OFF: &str = "agy_plugin_off";
const PLUGIN_OFF_WORDS: &str = "Claude Manager 的插件在这里没有作用，它的工具和计划模式都用不了。如果是关掉了，在终端执行 agy plugin enable claude-manager 开回来；如果是这个项目排除了它，请看项目里 .agents 的设置；都不是的话，等这个账号手上的事做完，再重新启动它。开回来以后再发送一次，计划模式会自己回来。";
/// Nobody could tell just now whether the plugin is in use.
const PLUGIN_UNSURE: &str = "agy_plugin_unsure";
const PLUGIN_UNSURE_WORDS: &str =
    "刚才没能确认计划模式里有没有人拦着改文件，可能是电脑太忙，所以这句没有发送。请再发送一次。";
/// Names a conversation went by, the newest last.
const KEPT_ALIASES: usize = 4;

/// What the program was asked, by the number of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Ask {
    Initialize,
    Begin,
    Fork,
    Load,
    /// A mode, a model or an effort.
    Setting,
    /// A mode, which `agy` did not say in time that it took.
    Late(PermissionModeId),
    /// A message.
    Prompt,
    /// Whether this app's plugin is on again.
    Look,
}

/// A look whether the plugin that was off is on again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Look {
    #[default]
    None,
    Wanted,
    Asked,
    /// It is off still: what goes next may go.
    Off,
}

#[derive(Debug, Default)]
pub(super) struct Link {
    /// The lines of this program read so far.
    pub(super) last_line: u64,
    next_ask: u64,
    asks: BTreeMap<u64, Ask>,
    look: Look,
    /// `agy`'s id of the conversation.
    pub(super) session: String,
    /// What is being told of its past.
    pub(super) reading: Option<Reader>,
    /// Its past was read, or it has none: what is told once more is known.
    pub(super) has_taken_up: bool,
    /// The program just made it out of another one.
    pub(super) is_fork: bool,
    /// It has only what came before one of the other's messages.
    pub(super) is_cut: bool,
    /// Somebody heard a word of it.
    pub(super) has_run: bool,
    /// Another program went on with it since it was read.
    pub(super) is_written_beside: bool,
    /// The program works as somebody who is not signed in any more.
    pub(super) is_outdated: bool,
}

impl Link {
    pub(super) fn bytes(&self) -> usize {
        self.reading.as_ref().map_or(0, Reader::bytes)
    }

    pub(super) fn new(start: &AgyStart) -> Self {
        Self {
            has_run: !matches!(start, AgyStart::New | AgyStart::Unheard { .. }),
            ..Self::default()
        }
    }
}

impl AgyConversation {
    pub(super) fn on_fact(&mut self, fact: AgyFact) {
        if self.is_ended() {
            if let AgyFact::Title(title) = fact {
                self.title = title;
            }
            return;
        }
        match fact {
            AgyFact::RelayOpened => {
                self.lose_link();
                self.phase = Phase::Opening;
                self.ask(ours::initialize(&self.setup.app_version), Ask::Initialize);
                self.start_timer(Purpose::Open, OPEN_WAIT_MS);
            }
            AgyFact::RelayLost => self.lose_link(),
            AgyFact::WrittenBeside => self.written_beside(),
            AgyFact::RelayExited => {
                let reason = if self.link.session.is_empty() {
                    ChatEndReason::Failed
                } else {
                    ChatEndReason::Exited
                };
                self.end(reason);
            }
            AgyFact::AnotherSignIn => self.link.is_outdated = true,
            AgyFact::Servers(servers) => {
                self.setup.names = names_of(&servers);
                self.setup.servers = servers;
            }
            AgyFact::PluginOff(is_off) => self.plugin_is_off(is_off),
            AgyFact::AccountStopping => self.end(ChatEndReason::Exited),
            AgyFact::Closing => self.close(),
            AgyFact::Title(title) => self.title = title,
            AgyFact::StartedInWorktree {
                path,
                change,
                name,
                branch,
            } => self.started_in_worktree(path, change, name, branch),
            AgyFact::ImageFailed { image, reason } => self.image_failed(&image, &reason),
        }
    }

    /// Without it nothing would keep a plan from changing files. What waits was to go while the
    /// conversation plans, and does not go in another mode by itself.
    pub(super) fn plugin_is_off(&mut self, is_off: bool) {
        if is_off && self.controls.plans_next() {
            self.hold_for_word();
        }
        let was_unheard = self.controls.is_unheard();
        self.setup.is_plugin_off = is_off;
        self.setup.is_off_told &= is_off;
        self.setup.had_word &= is_off;
        self.controls.plans(!is_off);
        if was_unheard && !is_off {
            // It plans again, and only a plan that is open keeps the daemon's.
            self.queue.release_held();
            self.queue.bring_daemons_forward();
            self.hold_for_plan();
        }
    }

    /// The person wants something sent. They may have switched the plugin on again; where not, it
    /// is theirs to say that it goes all the same, once they were told.
    pub(super) fn person_goes_on(&mut self) {
        self.setup.is_unsure_told = false;
        if self.controls.is_unheard() && self.setup.is_off_told {
            self.controls.note_word(true);
            self.queue.release_held();
        }
        self.wants_look();
    }

    /// Something else is to go: the plugin may be on again.
    pub(super) fn wants_look(&mut self) {
        if self.setup.is_plugin_off && self.link.look != Look::Asked {
            self.link.look = Look::Wanted;
        }
    }

    /// Asks for a look where one is wanted. Whether what goes next waits for it: what was to be
    /// planned goes in no other mode before.
    pub(super) fn waits_for_look(&mut self) -> bool {
        let has_given_way = self.controls.has_given_way();
        if self.controls.is_unheard() {
            self.goes_no_more();
        }
        let is_wanted = match self.link.look {
            Look::Wanted => true,
            Look::Asked => false,
            Look::Off if !self.controls.is_unheard() => false,
            Look::Off | Look::None => has_given_way && self.has_going(),
        };
        if is_wanted {
            self.link.look = Look::Asked;
            self.ask(ours::look(), Ask::Look);
            self.start_timer(Purpose::Look, LOOK_MS);
        }
        self.link.look == Look::Asked && has_given_way
    }

    /// Something goes next by itself.
    fn has_going(&self) -> bool {
        let goes_again = !self.handed.is_empty() && !self.controls.is_unheard();
        goes_again || !(self.queue.is_empty() || self.is_kept_for_person())
    }

    /// Something went: what goes after it needs a look of its own.
    pub(super) fn look_is_used(&mut self) {
        if self.link.look == Look::Off {
            self.link.look = Look::None;
        }
    }

    /// The answer; none where nobody could tell in time.
    pub(super) fn looked(&mut self, answer: Option<&Value>) {
        self.link.look = Look::None;
        self.timers.cancel(&Purpose::Look);
        let is_on = answer.and_then(|answer| answer["isOn"].as_bool());
        if is_on.is_none() && self.controls.has_given_way() {
            self.look_later();
        }
        if is_on == Some(true) {
            self.plugin_is_off(false);
        } else if is_on == Some(false) && std::mem::take(&mut self.setup.had_word) {
            // They said before that it goes all the same. Theirs still waits for them.
            self.link.look = Look::Off;
            self.controls.note_word(true);
            self.queue.release_held();
            self.queue.bring_daemons_forward();
        } else if self.controls.is_unheard() {
            self.hold_for_word();
        } else if is_on == Some(false) {
            self.link.look = Look::Off;
        } else if self.controls.has_given_way() && self.has_going() {
            self.setup.had_word = true;
            self.controls.note_word(false);
            self.hold_for_word();
            self.tell_plugin_unsure();
        }
    }

    pub(super) fn tell_plugin_off(&mut self) {
        if self.setup.is_plugin_off && !std::mem::replace(&mut self.setup.is_off_told, true) {
            let words = PLUGIN_OFF_WORDS.to_owned();
            self.add_told_notice(PLUGIN_OFF, BTreeMap::new(), Some(words));
        }
    }

    /// The conversation plans on: the relay looks again before the next message.
    pub(super) fn tell_plugin_unsure(&mut self) {
        if std::mem::replace(&mut self.setup.is_unsure_told, true) {
            return;
        }
        let words = PLUGIN_UNSURE_WORDS.to_owned();
        self.add_told_notice(PLUGIN_UNSURE, BTreeMap::new(), Some(words));
    }

    fn started_in_worktree(
        &mut self,
        path: String,
        change: WorktreeChange,
        name: String,
        branch: Option<String>,
    ) {
        self.setup.cwd = path;
        self.desktop.revision += 1;
        let body = ItemBody::Worktree {
            change,
            name,
            branch,
            base: None,
            default_branch: None,
        };
        let row = "worktree-start";
        if !self.items.contains(row) {
            self.add_entry(Entry::new(item_of(row, self.now, body)), true);
        }
    }

    pub(super) fn ask(&mut self, asked: Asked, ask: Ask) -> u64 {
        self.link.next_ask += 1;
        let id = self.link.next_ask;
        self.link.asks.insert(id, ask);
        self.send_line(ours::request(id, asked));
        id
    }

    /// The same, for a line that is to be filled in before it goes.
    pub(super) fn number(&mut self, ask: Ask) -> u64 {
        self.link.next_ask += 1;
        self.link.asks.insert(self.link.next_ask, ask);
        self.link.next_ask
    }

    pub(super) fn forget_ask(&mut self, id: u64) {
        self.link.asks.remove(&id);
    }

    pub(super) fn on_answer(&mut self, id: u64, outcome: Result<&Value, Refused<'_>>) {
        match self.link.asks.remove(&id) {
            Some(Ask::Prompt) => self.on_prompt_answered(id, outcome),
            Some(Ask::Setting) => self.on_setting(outcome),
            Some(Ask::Late(mode)) => {
                if outcome.is_ok() {
                    self.controls.took_late(mode);
                }
            }
            Some(Ask::Look) => self.looked(outcome.ok()),
            Some(ask) => match outcome {
                Ok(answer) => self.opened_step(ask, answer),
                Err(refused) => self.not_opened(ask, refused),
            },
            None => {}
        }
    }

    fn opened_step(&mut self, ask: Ask, answer: &Value) {
        self.start_timer(Purpose::Open, OPEN_WAIT_MS);
        match ask {
            Ask::Initialize => self.open_session(),
            Ask::Fork => {
                let Some(session) = text(answer, "sessionId").map(str::to_owned) else {
                    self.refuse(AgyRefusal::Failed(String::new()));
                    return;
                };
                self.named(&session);
                self.start = AgyStart::Resume { session };
                self.link.is_fork = true;
                self.open_session();
            }
            Ask::Begin => {
                let Some(session) = text(answer, "sessionId").map(str::to_owned) else {
                    self.refuse(AgyRefusal::Failed(String::new()));
                    return;
                };
                self.named(&session);
                self.start = AgyStart::Unheard { session };
                self.opened(answer);
            }
            Ask::Load => self.opened(answer),
            Ask::Setting | Ask::Late(_) | Ask::Prompt | Ask::Look => {}
        }
    }

    fn place(&self) -> Place<'_> {
        Place {
            cwd: &self.setup.cwd,
            servers: &self.setup.servers,
            eager_servers: &self.setup.eager_servers,
        }
    }

    fn open_session(&mut self) {
        let (asked, ask) = match &self.start {
            AgyStart::New => (self.beginning(), Ask::Begin),
            // Nothing stands before its first message.
            AgyStart::Fork { before, .. } if before.as_deref() == Some(BEGINNING) => {
                self.said.clear();
                (self.beginning(), Ask::Begin)
            }
            AgyStart::Fork { session, before } => {
                let step = before.as_deref().and_then(step_number);
                self.link.is_cut = step.is_some();
                (ours::fork(self.place(), session, step), Ask::Fork)
            }
            AgyStart::Resume { session } | AgyStart::Unheard { session } => {
                let session = session.clone();
                self.named(&session);
                self.link.reading = Some(Reader::new(&self.setup.names));
                (ours::load(self.place(), &session), Ask::Load)
            }
        };
        self.ask(asked, ask);
    }

    fn beginning(&self) -> Asked {
        ours::begin(self.place(), self.setup.instructions.as_deref())
    }

    /// `agy` has the conversation open. Its mode is told it before anything else is.
    fn opened(&mut self, answer: &Value) {
        if let Some(reader) = self.link.reading.take() {
            self.take_up(reader);
        }
        self.link.has_taken_up = true;
        self.not_in_the_past();
        self.tell_plugin_off();
        if self.controls.on_opened(answer) {
            self.out.news.push(AgyNews::Models {
                models: self.controls.models().to_vec(),
                default_model: self.controls.told_model().map(str::to_owned),
            });
        }
        self.tell_settings();
    }

    /// The next of what was chosen, as far as `agy` does not have it.
    pub(super) fn tell_settings(&mut self) {
        let session = self.link.session.clone();
        if self.controls.takes_no_mode() {
            self.mode_refused("");
        } else if let Some(asked) = self.controls.next_request(&session) {
            self.ask(asked, Ask::Setting);
            self.start_timer(Purpose::Setting, SETTING_MS);
        } else if self.phase == Phase::Opening && self.controls.is_settled() {
            self.timers.cancel(&Purpose::Open);
            self.phase = Phase::Open;
        }
    }

    /// Nobody answers: what waits for it is not to wait for ever.
    pub(super) fn setting_timed_out(&mut self) {
        let late = self.controls.asked_mode().map(Ask::Late);
        self.link.asks.retain(|_, ask| {
            if let Some(late) = late.filter(|_| *ask == Ask::Setting) {
                *ask = late;
            }
            *ask != Ask::Setting
        });
        self.on_setting(Err(Refused {
            code: 0,
            message: "",
        }));
    }

    /// `agy` may plan by now: it did not say in time whether it does.
    pub(super) fn is_plan_late(&self) -> bool {
        let plan = Ask::Late(PermissionModeId::Plan);
        self.link.asks.values().any(|ask| *ask == plan)
    }

    fn on_setting(&mut self, outcome: Result<&Value, Refused<'_>>) {
        self.timers.cancel(&Purpose::Setting);
        match self.controls.on_answer(outcome) {
            Some(Turned::Mode(why)) => {
                self.mode_refused(&why);
                return;
            }
            Some(Turned::Model(_)) => {
                let now = self.controls.told_model().unwrap_or_default().to_owned();
                self.add_notice(notice::MODEL_REREAD, &now);
            }
            Some(Turned::Effort(_)) => {
                let now = self.controls.told_effort().unwrap_or_default().to_owned();
                self.add_notice(notice::EFFORT_REREAD, &now);
            }
            None => {}
        }
        if self.phase == Phase::Opening {
            self.tell_settings();
        }
    }

    fn mode_refused(&mut self, why: &str) {
        if self.phase == Phase::Opening {
            self.refuse(AgyRefusal::ModeRefused(why.to_owned()));
            return;
        }
        // What waits was to go in that mode, and does not go in one that asks less.
        self.controls.give_up_mode();
        self.yes_came_back();
        self.hold_for_mode();
        if self.controls.has_given_way() {
            // It came of the person's word where they gave one: that takes another.
            self.controls.note_word(false);
            self.hold_for_word();
        }
        self.add_notice(notice::SUBMIT_FAILED, why);
    }

    fn not_opened(&mut self, ask: Ask, refused: Refused<'_>) {
        let is_unheard = matches!(self.start, AgyStart::Unheard { .. });
        if ask == Ask::Load && refused.is_missing() && is_unheard && !self.link.has_run {
            // Nothing was said in it, so nothing of it was kept.
            self.link.reading = Some(Reader::new(&self.setup.names));
            self.start = AgyStart::New;
            self.open_session();
            return;
        }
        let why = if refused.is_signed_out() {
            self.out.news.push(AgyNews::SignedOut);
            self.trouble = Some(ProviderTrouble::SignedOut);
            AgyRefusal::SignedOut
        } else if refused.is_missing() {
            AgyRefusal::Missing
        } else {
            let failure = Failure::refused(refused);
            self.out.news.extend(failure.news());
            self.trouble = failure.trouble();
            AgyRefusal::Failed(failure.words)
        };
        self.refuse(why);
    }

    fn named(&mut self, session: &str) {
        session.clone_into(&mut self.link.session);
        let session = session.to_ascii_lowercase();
        if self.chat.session == session {
            return;
        }
        let name = ChatRef {
            instance: self.chat.instance,
            session,
        };
        let old = std::mem::replace(&mut self.chat, name.clone());
        self.aliases.push(old);
        if self.aliases.len() > KEPT_ALIASES {
            self.aliases.remove(0);
        }
        self.out.named = Some(name);
    }

    /// Whether anybody heard a word of the conversation. Without any the next engine starts as
    /// [`AgyStart::Unheard`].
    pub fn has_run(&self) -> bool {
        self.link.has_run
    }

    /// The program is another one: what the one before was asked is never answered, and what ran
    /// in it is over.
    pub(super) fn lose_link(&mut self) {
        if self.is_plan_late() {
            // Nobody hears any more whether it took that: the next one is told.
            self.controls.took_late(PermissionModeId::Plan);
        }
        self.link.asks.clear();
        self.link.look = Look::None;
        self.link.reading = None;
        self.link.last_line = 0;
        self.link.is_outdated = false;
        self.timers.cancel(&Purpose::Open);
        self.timers.cancel(&Purpose::Setting);
        self.timers.cancel(&Purpose::Look);
        self.controls.link_lost();
        self.break_off();
        self.phase = Phase::Waiting;
    }

    /// Nothing that ran in the program goes on.
    fn break_off(&mut self) {
        self.turn_broke_off();
        self.keep_unread();
        self.left.clear();
        self.tools_are_gone();
        self.stopping = None;
        self.timers.cancel(&Purpose::Stop);
    }

    pub(super) fn open_timed_out(&mut self) {
        if matches!(self.phase, Phase::Waiting | Phase::Opening) {
            self.refuse(AgyRefusal::Failed(String::new()));
        }
    }

    /// `agy` does not open the conversation: it is over here, with why.
    fn refuse(&mut self, why: AgyRefusal) {
        self.refusal = Some(why);
        self.end(ChatEndReason::Failed);
        self.request(AgyRequest::Close);
    }

    /// The conversation can no longer be followed: what was open is settled, and what was not
    /// answered waits for whoever takes the conversation up.
    pub(super) fn end(&mut self, reason: ChatEndReason) {
        if self.is_ended() {
            return;
        }
        self.break_off();
        self.pass_plan();
        self.fail_open_cards();
        self.link.asks.clear();
        self.link.reading = None;
        self.desktop.revision += 1;
        self.controls.turn_ended();
        self.timers.cancel_all();
        self.tell_changed_turns();
        // The end is the log's last word: how the conversation stands comes before it.
        self.phase = Phase::Ended(reason);
        self.tell_values();
        self.emit(ChatEventBody::Ended { reason });
    }

    /// The turn that ran is over with its program.
    fn turn_broke_off(&mut self) {
        if !self.turn.is_running() {
            return;
        }
        let stopping = self.stopping.as_ref();
        let is_stopped = stopping.is_some_and(|stopping| stopping.why != Why::Closing);
        let is_unheard = !self.turn.is_held() && self.is_first_unheard();
        if is_unheard && !is_stopped {
            self.goes_again();
            return;
        }
        if is_unheard {
            self.keep_words();
        }
        self.finish_turn(if is_stopped || self.is_closing {
            How::Stopped
        } else {
            How::BrokenOff
        });
    }
}
