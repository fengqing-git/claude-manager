//! One task per host with a conversation with Antigravity: it owns the engine's conversation and
//! its timers, opens the way to the program, and takes everything in order from one loop, as
//! Claude's runner does (`crate::chat::runner`): the service's messages, the host's tap (the
//! lines that come and how the way fares), the engine's timers, and what changes in the account.

use std::collections::{HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use cm_chat::agy::{AgyConversation, AgyEffects, AgyInput};
use cm_chat::conversation::{CommandOutcome, SwitchReport};
use cm_model::InstanceId;
use cm_proto::chat::{ChatEndReason, ChatRef, ChatStatus, PermissionModeId, Timestamp};
use cm_proto::{ApiError, ErrorCode};
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::{Instant, sleep};

use super::Around;
use super::ask::Asking;
use super::kept::Keeper;
use super::left::Leaving;
use super::link::Link;
use super::listed::Title;
use super::programs::Slot;
use super::resting::{Place, placed};
use super::saying::Saying;
use crate::chat::effects::images::SendImages;
use crate::chat::handle::{RunnerEvent, RunnerStatus};
use crate::chat::persist::{Persister, SavedConversation};
use crate::chat::recovery::Recovery;
use crate::chat::runner::config::RunnerConfig;
use crate::chat::runner::timers::Timers;
use crate::chat::runner::{Counters, Message, RunnerExit, sleep_until};
use crate::chat_host::{Host, HostHold, Owned, RunnerSeat, TapState};
use crate::mcp::agy::opening::Given;

/// A relay, and what it is there for.
pub(super) enum Reached {
    /// To start a program, which has its place, works as whoever was signed in then and is given
    /// these tools.
    Program(Owned, Slot, u64, Given),
    /// To the program that runs already.
    Way(Owned),
    /// To answer what the app asks while no program runs.
    Answers(Owned),
    /// Nobody can, for this.
    NoAnswers(ApiError),
}

pub(super) type Opening = Pin<Box<dyn Future<Output = Result<Reached, ApiError>> + Send>>;

pub(super) struct AgyRunner {
    pub(super) host: Arc<Host>,
    /// The host's folder as Linux names it; none for one Linux cannot see.
    pub(super) folder: Option<String>,
    pub(super) around: Arc<Around>,
    pub(super) config: RunnerConfig,
    pub(super) conversation: AgyConversation,
    pub(super) tap: watch::Receiver<TapState>,
    /// The host stays while no relay runs in it; let go once the conversation is over.
    pub(super) seat: Option<RunnerSeat>,
    /// A rebuild keeps the host until its relay is open.
    pub(super) hold: Option<HostHold>,
    /// The host is not idle: a turn runs, or a command in the background.
    pub(super) working: Option<HostHold>,
    pub(super) link: Link,
    pub(super) opening: Option<Opening>,
    /// A relay is opened then.
    pub(super) open_at: Option<Instant>,
    /// What ends is waited for no longer than this.
    pub(super) ending_until: Option<Instant>,
    /// Where the next program waits for its place, or has it already.
    pub(super) place: Option<Place>,
    /// What ends the program before, over another host.
    pub(super) leaving: Option<Leaving>,
    /// The engine takes what the program says: it was told that there is one.
    pub(super) is_followed: bool,
    /// `agy` had the conversation open for this runner.
    pub(super) is_linked: bool,
    /// The keeper opened the worktree the conversation was to begin in.
    pub(super) is_in_worktree: bool,
    /// The program was not given the line that begins the turn: another one gets it.
    pub(super) is_passed_on: bool,
    /// The last program did not begin what waits, for another one that has the conversation.
    pub(super) is_turned_away: bool,
    /// The program was refused for its key or its sign-in, and nothing went well since.
    pub(super) is_sign_in_doubted: bool,
    pub(super) timers: Timers,
    pub(super) asking: Asking,
    /// What was asked while no relay was there to hear it, each line with its newline.
    pub(super) unasked: Vec<String>,
    /// What an earlier runner gave a program, by the keys: it is kept before that, and only after
    /// that taken from what waits.
    pub(super) given: HashSet<String>,
    pub(super) images: SendImages,
    pub(super) kept: Keeper,
    pub(super) saying: Saying,
    /// The name the service's viewers have for the conversation.
    pub(super) known_as: ChatRef,
    /// That name is the daemon's own: `agy` has not named the conversation yet.
    pub(super) is_stand_in: bool,
    /// The sessions this host ran before the conversation.
    pub(super) chain: Vec<ChatRef>,
    pub(super) title: Title,
    pub(super) shown_status: ChatStatus,
    pub(super) mode: Option<PermissionModeId>,
    pub(super) picked_model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) ended: Option<ChatEndReason>,
    /// Why Antigravity could not start the conversation.
    pub(super) refused: Option<ErrorCode>,
    /// Who waits to hear what came of the switch of the model or the effort they asked for.
    pub(super) switch_waiters: Vec<oneshot::Sender<SwitchReport>>,
    /// The program has none of this computer's MCP servers: they did not get ready in time.
    pub(super) lacks_tools: bool,
    /// The desktop's revision when it was last said to have changed, and whether tools lacked.
    pub(super) desktop_shown: Option<(u64, bool)>,
    /// The desktop's revision when the running tasks in the status were last worked out.
    pub(super) tasks_shown: Option<u64>,
    pub(super) account_changes: Option<broadcast::Receiver<InstanceId>>,
    pub(super) persisted: Option<SavedConversation>,
    pub(super) persister: Persister,
    pub(super) events: broadcast::Sender<RunnerEvent>,
    /// The conversation's status, which every runner it has in turn keeps.
    pub(super) status: Arc<watch::Sender<RunnerStatus>>,
    /// Inputs that what the runner did gave rise to, fed once the current one is done.
    pub(super) pending: VecDeque<AgyInput>,
    pub(super) counters: Counters,
    pub(super) is_account_told: bool,
    /// It is let go: what the conversation runs ends first.
    pub(super) is_closing: bool,
    /// Its turn was stopped, or had the time for that: its program ends.
    pub(super) is_leaving: bool,
    /// What the keeper was asked as the conversation was let go, until that is written; none
    /// where it was let go without such a question.
    pub(super) last_words: Option<Vec<String>>,
    /// It is let go though nobody gave the conversation up: its turn is not stopped first.
    pub(super) gives_way: bool,
    /// The engine wants the program ended: nothing is left to stop.
    pub(super) is_close_asked: bool,
    pub(super) closers: Vec<oneshot::Sender<()>>,
    pub(super) is_done: bool,
    /// Why the task ends, once that is known.
    pub(super) exit: Option<RunnerExit>,
    /// The breaks of this conversation, shared with its supervisor.
    pub(super) recovery: Arc<Recovery>,
}

/// How the relay on its way fared, once.
async fn opened(opening: &mut Option<Opening>) -> Result<Reached, ApiError> {
    match opening {
        Some(on_its_way) => {
            let opened = on_its_way.await;
            *opening = None;
            opened
        }
        None => std::future::pending().await,
    }
}

/// Resolves when something of `account` may have changed.
pub(super) async fn changed(
    changes: &mut Option<broadcast::Receiver<InstanceId>>,
    account: InstanceId,
) {
    while let Some(receiver) = changes {
        match receiver.recv().await {
            Ok(changed) if changed != account => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => *changes = None,
        }
    }
    std::future::pending().await
}

/// Resolves when the program is to make room for another conversation's.
async fn is_wanted(slot: Option<&Slot>) {
    match slot {
        Some(slot) => slot.is_wanted().await,
        None => std::future::pending().await,
    }
}

/// How long the host of a runner that panicked stays for the supervisor to build another: longer
/// than that one waits for what is still written.
const REBUILD_WAIT: Duration = Duration::from_secs(10);

/// The relay goes with a runner that panicked, and with the last of its programs a host goes too.
impl Drop for AgyRunner {
    fn drop(&mut self) {
        if std::thread::panicking()
            && let Some(hold) = self.host.hold()
        {
            tokio::spawn(async move {
                sleep(REBUILD_WAIT).await;
                drop(hold);
            });
        }
    }
}

impl AgyRunner {
    pub(super) async fn run(
        mut self,
        mut messages: mpsc::Receiver<Message>,
        first: AgyEffects,
    ) -> RunnerExit {
        tracing::info!(host = %self.host.id, is_rebuilt = self.config.rebuild.is_some(), "running a conversation with Antigravity");
        self.apply(first).await;
        self.restore().await;
        self.begin().await;
        self.settle().await;
        while !self.is_done {
            let account = self.host.instance;
            // One that begins, ends or has lost its way cannot make room any sooner.
            let slot = self.link.slot.as_ref().filter(|_| self.is_reached());
            tokio::select! {
                message = messages.recv() => match message {
                    Some(message) => self.on_message(message).await,
                    None => self.done(),
                },
                changed = self.tap.changed() => match changed {
                    Ok(()) => self.follow().await,
                    Err(_) => self.done(),
                },
                opened = opened(&mut self.opening) => self.on_opened(opened).await,
                () = sleep_until(self.timers.next()) => self.fire_timers().await,
                () = sleep_until(self.open_at) => self.open_again().await,
                () = sleep_until(self.ending_until) => self.ending_overdue().await,
                () = sleep_until(self.saying.keep_at) => self.keep_saying().await,
                // What that calls for, `settle` sees to.
                () = changed(&mut self.account_changes, account) => {}
                () = is_wanted(slot) => self.make_room().await,
                // As above.
                () = placed(&mut self.place) => {}
            }
            self.settle().await;
        }
        self.stopped_by_itself();
        tracing::info!(
            host = %self.host.id,
            unreadable = self.counters.unreadable_lines,
            "the runner of a conversation with Antigravity ended"
        );
        self.exit.take().unwrap_or(RunnerExit::Stopped)
    }

    /// Feeds the engine `input` and does what it asks, then what that gave rise to.
    pub(super) async fn feed(&mut self, input: AgyInput) -> Option<CommandOutcome> {
        if !matches!(input, AgyInput::Fact(_)) {
            self.tell_outdated().await;
        }
        let mut effects = self.conversation.handle(Timestamp::now(), input);
        let reply = effects.reply.take();
        self.apply(effects).await;
        self.drain().await;
        reply
    }

    /// Feeds the inputs the runner's own doings gave rise to.
    pub(super) async fn drain(&mut self) {
        while let Some(next) = self.pending.pop_front() {
            let effects = self.conversation.handle(Timestamp::now(), next);
            self.apply(effects).await;
        }
    }

    async fn fire_timers(&mut self) {
        for timer in self.timers.due(Instant::now()) {
            self.feed(AgyInput::Timer(timer)).await;
        }
    }

    /// What the end of an input leaves to do.
    async fn settle(&mut self) {
        if self.is_done {
            return;
        }
        if self.is_closing {
            self.give_up_place();
            self.go_on_closing().await;
        } else if self.conversation.is_ended() {
            self.give_up_place();
            self.end_after_the_conversation().await;
        } else {
            if std::mem::take(&mut self.is_passed_on) {
                self.pass_on().await;
            }
            self.rest_if_outdated().await;
            self.wake();
            self.tell_still();
        }
        self.tell_standing();
        self.tell_work();
    }

    /// The runner is let go: whatever ended under it before stays its reason.
    pub(super) fn done(&mut self) {
        self.is_done = true;
        self.exit.get_or_insert(RunnerExit::Done);
        for closer in self.closers.drain(..) {
            let _ = closer.send(());
        }
        // Nobody would be there to tell it once the runner is gone.
        self.end_what_is_left();
    }
}
