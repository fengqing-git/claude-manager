//! The program's life, and the conversation's with it: started once the account's Antigravity is
//! ready and there is a place for one more, followed over whatever way there is to it, and
//! started again when it ended though nobody wanted that. A way that breaks says nothing of the
//! program, which its keeper has: another way goes on where that one stopped.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_chat::agy::{AgyFact, AgyInput, AgyWaiting};
use cm_chat::conversation::{SwitchPart, WaitingMessage, WantedSwitch};
use cm_proto::chat::Timestamp;
use cm_proto::{ApiError, ChatHostRole, ErrorCode};
use tokio::time::Instant;

use super::link::{Stage, Then};
use super::program::{self, Begin, Wants, Worktree};
use super::refusals;
use super::resting::Place;
use super::runner::{AgyRunner, Reached};
use crate::chat::recovery::{self, Breakage};
use crate::chat::runner::RunnerExit;
use crate::chat_host::TapRole;
use crate::mcp::agy::opening;
use crate::mcp::session::{NoTools, is_tools_late, tools_late};

/// How long after a way broke the next one is opened, time and again. The keeper waits five
/// minutes for somebody to come back, then ends the program.
const WAYS: [u64; 12] = [0, 1, 5, 25, 30, 30, 30, 30, 30, 30, 30, 30];

impl AgyRunner {
    pub(super) async fn begin(&mut self) {
        let rebuild = self.config.rebuild.as_ref();
        match rebuild.map(|rebuild| (rebuild.is_given_up, rebuild.cause, rebuild.delay)) {
            None => self.open_program(),
            Some((false, _, delay)) => self.open_at = Some(Instant::now() + delay),
            Some((true, cause, _)) => {
                let count = self.recovery.count(Instant::now());
                self.host
                    .set_recovery(Some(recovery::stopped(cause, count)));
                self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
            }
        }
    }

    /// The wait before a program is started again, or a way to it opened, is over. An account
    /// somebody stopped meanwhile stays stopped.
    pub(super) async fn open_again(&mut self) {
        self.open_at = None;
        if !self.around.accounts.is_up(self.host.instance) {
            self.account_stopped().await;
        } else if self.link.stage == Stage::Down {
            self.open_program();
        } else {
            self.open_way();
        }
    }

    async fn account_stopped(&mut self) {
        self.is_account_told = true;
        self.host.set_recovery(None);
        self.feed(AgyInput::Fact(AgyFact::AccountStopping)).await;
    }

    /// Sets out to start a program; [`Self::on_opened`] hears how that went.
    pub(super) fn open_program(&mut self) {
        self.open_at = None;
        self.link.stage = Stage::Down;
        let host = Arc::clone(&self.host);
        let around = Arc::clone(&self.around);
        let folder = self.folder.clone();
        let role = program::role();
        let leaving = self.leaving.take();
        let conversation = (!self.is_stand_in).then(|| self.known_as.session.clone());
        let place = match self.place.take() {
            Some(Place::Taken(slot)) => {
                self.host.set_recovery(None);
                Some(slot)
            }
            Some(Place::Awaited(_)) | None => None,
        };
        let session = self.known_as.session.clone();
        let cwd = self.conversation.cwd().to_owned();
        let owned = self.config.owned.as_ref();
        let own = owned.map(|owned| owned.server.clone());
        self.opening = Some(Box::pin(async move {
            if folder.is_none() {
                return Err(refusals::unseen_folder(&host.cwd));
            }
            // What ends the one before would end this one.
            if let Some(leaving) = leaving {
                leaving.over().await;
            }
            let account = host.instance;
            around.accounts.ready(account).await?;
            if let Some(conversation) = &conversation {
                around.elsewhere.refuse(account, conversation).await?;
            }
            let slot = match place {
                Some(slot) => slot,
                None => {
                    let (limit, places) = around.places(account);
                    let slot = around.programs.take(account, places).await;
                    slot.ok_or_else(|| refusals::limit_reached(limit))?
                }
            };
            let given = around.tools.given(opening::Opening {
                account,
                host: &host.id,
                session: &session,
                folder: Path::new(&host.cwd),
                cwd: &cwd,
                own: own.as_ref(),
            });
            let given = given.await.map_err(|NoTools| tools_late())?;
            let works_as = around.accounts.sign_ins(account);
            let relay = around.opener.open(&host, ChatHostRole::Bridge, role);
            Ok(Reached::Program(relay.await?, slot, works_as, given))
        }));
    }

    fn open_way(&mut self) {
        let host = Arc::clone(&self.host);
        let opener = Arc::clone(&self.around.opener);
        let role = program::role();
        self.opening = Some(Box::pin(async move {
            let relay = opener.open(&host, ChatHostRole::Bridge, role);
            Ok(Reached::Way(relay.await?))
        }));
    }

    pub(super) async fn on_opened(&mut self, opened: Result<Reached, ApiError>) {
        match opened {
            Ok(Reached::Program(owned, slot, works_as, given)) => {
                self.link.begin(owned, slot, works_as);
                // The relay's role now keeps the host.
                self.hold = None;
                self.lacks_tools = given.lacks_tools;
                for fact in [
                    AgyFact::Servers(given.servers),
                    AgyFact::PluginOff(given.is_plugin_off),
                ] {
                    self.feed(AgyInput::Fact(fact)).await;
                }
            }
            Ok(Reached::Way(owned) | Reached::Answers(owned)) => self.link.reopen(owned),
            // The conversation rests on, whatever is in the way: its next message hears of that.
            Ok(Reached::NoAnswers(error)) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "nobody can answer what is asked about a conversation with Antigravity");
                self.way_broke().await;
                return;
            }
            Err(error) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "could not reach the program of a conversation with Antigravity");
                self.not_opened(error).await;
                return;
            }
        }
        // It may run by now, of which the tap tells only once.
        self.follow().await;
    }

    async fn not_opened(&mut self, error: ApiError) {
        // One of the crew's without its tools is over, also after a break: the crew starts it
        // again later.
        if is_tools_late(&error) && !self.is_closing {
            self.refuse(error).await;
            return;
        }
        let is_first = self.config.rebuild.is_none() && !self.is_linked;
        if !is_first && matches!(error.code, ErrorCode::InstanceNotRunning | ErrorCode::Busy) {
            self.account_stopped().await;
        } else if self.link.is_wanted() || self.is_closing {
            self.way_broke().await;
        } else if !self.is_stand_in && error.code == ErrorCode::ChatLimitReached && self.may_go_on()
        {
            // It had a place once: under this daemon, or under one before.
            self.await_place();
        } else if !is_first && !says_what_to_mend(error.code) {
            self.go_on(Breakage::StartFailed).await;
        } else {
            self.refuse(error).await;
        }
    }

    /// The relay runs: its program, then what it is there for.
    async fn greet(&mut self) {
        if !self.link.is_wanted() && !self.link.is_ending() {
            self.greet_to_ask();
            return;
        }
        let folder = self.folder.clone().unwrap_or_default();
        let run = self.link.run().map(|(run, read)| (run.to_owned(), read));
        let opening = if let Some((run, read)) = &run {
            let (run, read) = (run.as_str(), *read);
            program::opening(&self.host.id, &folder, Wants::Join { run, read })
        } else {
            let worktree = self.worktree_to_open().await;
            let cwd = self.conversation.cwd();
            let begin = Begin {
                session: (!self.is_stand_in).then_some(self.known_as.session.as_str()),
                works_in: Some(cwd).filter(|cwd| worktree.is_none() && *cwd != folder),
                worktree: worktree.as_ref().map(Worktree::from),
                trusts_folder: self.config.trusts_folder,
            };
            program::opening(&self.host.id, &folder, Wants::New(begin))
        };
        self.link.greet(opening);
    }

    /// What the tap says changed: how the host and its account fare, then the relay's lines and
    /// its end.
    pub(super) async fn follow(&mut self) {
        let tap = self.tap.borrow_and_update().clone();
        if tap.is_removed {
            // Gone for good: every viewer still on it hears that it ended.
            self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
            self.done();
            return;
        }
        if tap.is_account_stopping && !self.is_account_told {
            self.is_account_told = true;
            // Its keeper goes with its Linux.
            self.link.is_gone();
            self.feed(AgyInput::Fact(AgyFact::AccountStopping)).await;
        }
        if tap.is_leaving {
            self.begin_closing().await;
        }
        if (tap.is_ending || tap.ended.is_some()) && !self.conversation.is_ended() {
            // Nothing is opened in it any more. What runs is ended beside it.
            self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
        }
        let Some(role) = tap.bridge.filter(|role| self.link.is_of(role.generation)) else {
            return;
        };
        if role.state == TapRole::Running && self.link.is_new() {
            self.greet().await;
        }
        self.read_lines(role.next).await;
        if role.state.is_over() && self.link.is_of(role.generation) && !self.is_done {
            // Every line it wrote was read: the host keeps none of them in memory past it.
            self.host.tap.forget_lines(role.generation);
            self.link.drop_way();
            self.way_broke().await;
        }
    }

    async fn read_lines(&mut self, until: u64) {
        let host = Arc::clone(&self.host);
        while let ControlFlow::Continue(read) = self.link.read(&host, until).await {
            for heard in read.heard {
                self.on_heard(heard).await;
                if self.is_done || !self.link.has_way() {
                    return;
                }
            }
            if read.is_broken {
                tracing::warn!(host = %self.host.id, "a line of a conversation with Antigravity was lost on its way; it is asked for again");
                self.link.drop_way();
                self.way_broke().await;
                return;
            }
        }
    }

    /// There is no way to the program.
    async fn way_broke(&mut self) {
        self.unasked.clear();
        match self.link.stage {
            // It only answered what was asked.
            Stage::Down | Stage::Resting => {
                self.asking.nobody_answers();
                if self.is_closing {
                    self.let_go().await;
                }
            }
            // It was told to go, and may have gone without a word.
            Stage::Ending(_) => self.program_ended().await,
            Stage::Starting | Stage::Up if self.is_closing => self.program_ended().await,
            Stage::Starting | Stage::Up if !self.may_go_on() => {
                self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
            }
            // Its keeper never answered: whatever is there, the next one ends.
            Stage::Starting | Stage::Up if self.link.run().is_none() => {
                self.broke(Breakage::StartFailed).await;
            }
            Stage::Starting | Stage::Up => {
                let tries = self.link.tries as usize;
                self.link.tries += 1;
                if tries > 0 {
                    let shown = recovery::rebuilding(Breakage::BridgeEnded, self.link.tries - 1);
                    self.host.set_recovery(Some(shown));
                }
                let Some(wait) = WAYS.get(tries) else {
                    tracing::warn!(host = %self.host.id, "no way to the program of a conversation with Antigravity opens again; it starts another");
                    self.broke(Breakage::BridgeEnded).await;
                    return;
                };
                self.open_at = Some(Instant::now() + Duration::from_secs(*wait));
            }
        }
    }

    /// Whether what ended under the conversation is started again.
    fn may_go_on(&self) -> bool {
        !self.conversation.is_ended()
            && !self.is_closing
            && !self.is_account_told
            && !self.tap.borrow().is_account_stopping
            && self.host.is_steady()
    }

    /// The program ended, or is not to be reached, though nobody wanted that.
    pub(super) async fn broke(&mut self, cause: Breakage) {
        let then = if self.is_closing || self.conversation.is_ended() {
            Then::Over
        } else {
            Then::Again(cause)
        };
        self.leave_program(AgyFact::RelayLost).await;
        self.end_program(then).await;
    }

    /// The engine hears by `fact` that there is no program now, and that there will be one.
    pub(super) async fn leave_program(&mut self, fact: AgyFact) {
        if std::mem::take(&mut self.is_followed) && !self.conversation.is_ended() {
            self.feed(AgyInput::Fact(fact)).await;
        }
    }

    /// After `cause` another program goes on with the conversation: soon where something waits
    /// for it, else with the next message.
    pub(super) async fn go_on(&mut self, cause: Breakage) {
        if self.recovery.is_off() || !self.may_go_on() {
            self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
            return;
        }
        if self.is_linked && !self.conversation.has_next() {
            self.host.set_recovery(None);
            self.end_what_is_left();
            self.link.stage = Stage::Resting;
            return;
        }
        let now = Instant::now();
        let Some(attempt) = self.recovery.claim(now) else {
            let count = self.recovery.count(now);
            tracing::warn!(host = %self.host.id, cause = cause.word(), rebuilds = count, "a conversation with Antigravity broke too often; it stays ended until it is continued");
            self.host
                .set_recovery(Some(recovery::stopped(cause, count)));
            self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
            return;
        };
        tracing::warn!(host = %self.host.id, cause = cause.word(), "the program of a conversation with Antigravity ended under it; another one goes on");
        self.host
            .set_recovery(Some(recovery::rebuilding(cause, attempt.number)));
        self.open_at = Some(now + attempt.delay);
    }

    /// `agy` has the conversation open.
    pub(super) fn linked(&mut self) {
        if self.is_followed && self.conversation.is_open() {
            self.host.set_recovery(None);
            if !std::mem::replace(&mut self.is_linked, true) {
                // It may say nothing more before somebody speaks.
                self.refresh_status();
            }
        }
    }

    /// The conversation could not begin, or cannot go on, for `error`, which its host says from
    /// now on. Nothing of it is reached over that host any more.
    pub(super) async fn refuse(&mut self, error: ApiError) {
        self.say_refusal(error);
        self.feed(AgyInput::Fact(AgyFact::RelayExited)).await;
    }

    pub(super) fn say_refusal(&mut self, error: ApiError) {
        self.refused = Some(error.code);
        self.host.set_recovery(None);
        self.end_what_is_left();
        self.link.is_down(Stage::Down);
        self.host.refuse_bridge(error);
    }

    /// The task ends though nobody let it go: the host is kept for the supervisor to rebuild the
    /// conversation in it.
    pub(super) fn stopped_by_itself(&mut self) {
        if self.exit.is_some() || self.recovery.is_off() || self.conversation.is_ended() {
            return;
        }
        if let Some(hold) = self.hold.take().or_else(|| self.host.hold()) {
            tracing::warn!(host = %self.host.id, "the runner of a conversation with Antigravity stopped by itself; rebuilding it");
            self.exit = Some(RunnerExit::Broken {
                cause: Breakage::RunnerStopped,
                hold,
                texts: Vec::new(),
            });
            self.refresh_status();
        }
    }

    /// What a restart or an earlier runner kept goes back to the engine: a switch, which goes
    /// before anything else, what was taken back, which stays so, the messages that wait, and
    /// that the last end was not seen.
    pub(super) async fn restore(&mut self) {
        if let Some(switch) = self.config.switch.take() {
            let value = |part: Option<SwitchPart>| part.map(|part| part.value);
            let wanted = WantedSwitch {
                model: value(switch.model),
                effort: value(switch.effort),
                is_from_menu: false,
            };
            self.feed(AgyInput::SwitchWhenIdle(wanted)).await;
        }
        let withdrawn = std::mem::take(&mut self.config.withdrawn);
        self.conversation
            .take_up_withdrawn(Timestamp::now(), withdrawn);
        let mut waiting = Vec::new();
        for saved in std::mem::take(&mut self.config.queue) {
            self.images.adopt(&self.host, &saved.images);
            let is_given = !saved.is_held && self.given.contains(&saved.key);
            let is_handed = saved.is_handed || is_given;
            waiting.push(AgyWaiting {
                message: WaitingMessage {
                    key: saved.key,
                    text: saved.text,
                    images: saved.images.into_iter().map(|image| image.image).collect(),
                    is_held: saved.is_held,
                },
                is_handed,
                in_vain: saved.in_vain,
            });
        }
        self.given.clear();
        let limit = self.config.limit.take();
        // Until now the status kept it unseen (`refresh_status`); from here the engine does.
        let is_unseen = std::mem::take(&mut self.config.is_unseen);
        if waiting.is_empty() && !is_unseen {
            return;
        }
        let effects = self
            .conversation
            .restore(Timestamp::now(), waiting, limit, is_unseen);
        self.apply(effects).await;
        self.drain().await;
    }
}

/// Whether trying again would come to the same, until somebody mends what `code` names.
fn says_what_to_mend(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::ChatLimitReached
            | ErrorCode::ConversationInUse
            | ErrorCode::FolderForbidden
            | ErrorCode::ProviderNotInstalled
            | ErrorCode::ProviderSignedOut
            | ErrorCode::ProviderKeyRefused
            | ErrorCode::ProviderSuspended
            | ErrorCode::ProviderQuotaReached
            | ErrorCode::ProviderSettingsBroken
    )
}
