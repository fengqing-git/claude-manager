//! The copy a conversation may go on in for another account (`chat::account_copy`). Once Claude
//! Code's question is answered, by the person at the terminal or by the runner, Linux is asked
//! for the copy, so that everything goes by it before the first message. Should that not find
//! one, the first line that names another session than was taken up asks again, before the line
//! is taken: the conversation then goes on in the copy with its past. Nothing is done about a
//! session that Linux does not say is the copy.

use std::time::Duration;

use cm_chat::conversation::{Fact, Input};
use cm_chat::wire::{BridgeEvent, BridgeMessage, HistoryMessage};
use tokio::sync::oneshot;
use tokio::time::Instant;

use super::Runner;
use super::account_switch::AccountSwitch;
use super::config::LaunchStart;
use crate::chat::account_copy::{AccountCopy, Candidate, Listed};

/// When Linux is asked after the question is gone, each counted from the answer before: the copy
/// is there at once, but the person may sign in to the other account instead, or still think.
const ASK_AFTER: [Duration; 8] = [
    Duration::ZERO,
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
    Duration::from_secs(8),
    Duration::from_secs(15),
    Duration::from_secs(30),
    Duration::from_secs(60),
];
/// How long a line that names another session waits for Linux to say whether that is the copy.
const NAMED_WAIT: Duration = Duration::from_secs(5);
/// The commands with which the person makes a branch of the conversation: a copy too, but theirs.
const BRANCHES: [&str; 2] = ["branch", "fork"];

#[derive(Debug)]
enum Look {
    /// Nothing to ask: the question did not show, shows now, or was asked about for long enough.
    Rests,
    /// Linux is asked at `at`, after `asked` answers without a copy.
    Due { at: Instant, asked: usize },
    Asked {
        answer: oneshot::Receiver<Option<AccountCopy>>,
        asked: usize,
    },
}

/// What the runner is told of the copy.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CopyNews {
    /// It is time to ask Linux.
    Due,
    Found(AccountCopy),
    /// The copies kept so far have all that was kept of their originals.
    CarriedOver,
}

/// Looks for the copy that the `claude` running now may go on in.
#[derive(Debug)]
pub(crate) struct CopyWatch {
    /// The conversation it took up; none once a turn began in it, or the copy is known.
    original: Option<String>,
    /// The conversation it was in, and the copy it went on in: a `hello` may name the first
    /// still.
    went: Option<(String, String)>,
    look: Look,
    is_question_behind: bool,
    /// What Linux says, whenever that is, of a session that was named before it could: also of
    /// one that another `claude` has taken up since.
    late: Option<oneshot::Receiver<Option<AccountCopy>>>,
    /// Says when the copies kept so far were carried over.
    carried: Option<oneshot::Receiver<()>>,
}

impl CopyWatch {
    pub(crate) fn new() -> Self {
        Self {
            original: None,
            went: None,
            look: Look::Rests,
            is_question_behind: false,
            late: None,
            carried: None,
        }
    }

    /// A `claude` starts as `start`: only one that takes a conversation up can go on in a copy.
    fn begins(&mut self, start: &LaunchStart) {
        self.original = match start {
            LaunchStart::Resume { session } => Some(session.clone()),
            LaunchStart::New { .. } | LaunchStart::Fork { .. } => None,
        };
        self.went = None;
        self.look = Look::Rests;
        self.is_question_behind = false;
    }

    /// Whether `session` is taken for the copy that the conversation went on in.
    pub(super) fn is_in(&self, session: &str) -> bool {
        self.went.as_ref().is_some_and(|(_, copy)| copy == session)
    }

    pub(super) fn ends(&mut self) {
        self.original = None;
        self.look = Look::Rests;
    }

    /// Whether the question was answered, as the screen shows now.
    pub(super) fn question(&mut self, is_behind: bool) {
        if self.original.is_none() || self.is_question_behind == is_behind {
            return;
        }
        self.is_question_behind = is_behind;
        self.look = if is_behind {
            Look::Due {
                at: Instant::now() + ASK_AFTER[0],
                asked: 0,
            }
        } else {
            Look::Rests
        };
    }

    fn asked(&mut self, receiver: oneshot::Receiver<Option<AccountCopy>>) {
        let asked = match self.look {
            Look::Due { asked, .. } => asked,
            Look::Rests | Look::Asked { .. } => ASK_AFTER.len(),
        };
        self.look = Look::Asked {
            answer: receiver,
            asked,
        };
    }

    /// The next thing to do about a copy; safe to drop and call again.
    pub(crate) async fn news(&mut self) -> CopyNews {
        let Self {
            look,
            late,
            carried,
            ..
        } = self;
        tokio::select! {
            news = look.news() => news,
            copy = said_late(late) => CopyNews::Found(copy),
            () = carried_over(carried) => CopyNews::CarriedOver,
        }
    }
}

impl Look {
    async fn news(&mut self) -> CopyNews {
        loop {
            match self {
                Self::Rests => return std::future::pending().await,
                Self::Due { at, .. } => {
                    tokio::time::sleep_until(*at).await;
                    return CopyNews::Due;
                }
                Self::Asked { answer, asked } => {
                    let found = answer.await.ok().flatten();
                    let next = *asked + 1;
                    *self = match ASK_AFTER.get(next) {
                        Some(wait) => Self::Due {
                            at: Instant::now() + *wait,
                            asked: next,
                        },
                        None => Self::Rests,
                    };
                    if let Some(copy) = found {
                        return CopyNews::Found(copy);
                    }
                }
            }
        }
    }
}

/// The copy that Linux says it was after all; never where it was none.
async fn said_late(late: &mut Option<oneshot::Receiver<Option<AccountCopy>>>) -> AccountCopy {
    if let Some(answer) = late {
        let copy = answer.await.ok().flatten();
        *late = None;
        if let Some(copy) = copy {
            return copy;
        }
    }
    std::future::pending().await
}

/// Once whoever carries the copies over says it is done; never where that failed, which the next
/// start of the conversation sees to.
async fn carried_over(carried: &mut Option<oneshot::Receiver<()>>) {
    if let Some(done) = carried {
        let is_done = done.await.is_ok();
        *carried = None;
        if is_done {
            return;
        }
    }
    std::future::pending().await
}

impl Runner {
    /// A `claude` is started as `start`: the question whose the conversation is, and the copy it
    /// may lead to, are looked for from here.
    pub(super) fn looks_for_copy(&mut self, start: &LaunchStart) {
        self.account_switch = AccountSwitch::for_start(start, crate::cross_account::ANSWERS);
        // A crew's conversation is its goal's or its task's, never kept by its session.
        if self.config.owned.is_none() {
            self.copy_watch.begins(start);
        }
    }

    /// Whether a `hello` may name the copy: the question was answered, and no turn began since.
    pub(super) fn may_name_copy(&self) -> bool {
        let has_appeared = self
            .account_switch
            .as_ref()
            .is_some_and(AccountSwitch::has_appeared);
        has_appeared && (self.config.owned.is_some() || self.copy_watch.original.is_some())
    }

    pub(super) async fn on_copy_news(&mut self, news: CopyNews) {
        match news {
            CopyNews::Due => {
                let Some((original, ready)) =
                    self.copy_watch.original.clone().zip(self.ready.as_ref())
                else {
                    self.copy_watch.ends();
                    return;
                };
                let candidate = Candidate::OfLaunch(ready.rendezvous.clone());
                let answer = self.opener.account_copy(&self.host, &original, candidate);
                self.copy_watch.asked(answer);
            }
            CopyNews::Found(copy) => self.goes_on_in_copy(copy).await,
            CopyNews::CarriedOver => {
                self.config.copied.clear();
                self.host.lock().handing_over.clear();
                self.after_input();
                // By the title that was kept for it.
                self.ask_title();
            }
        }
    }

    /// `message` may be the first to name the session that `claude` goes on in: where that is the
    /// copy, the conversation goes on in it before the line is taken.
    pub(super) async fn look_for_named_copy(&mut self, message: &BridgeMessage) {
        let (session, is_turn) = match message {
            BridgeMessage::Hello(hello) => (hello.session.as_deref(), false),
            BridgeMessage::Event {
                event: BridgeEvent::TurnStart { session, .. },
            } => (session.as_deref(), true),
            BridgeMessage::Event {
                event: BridgeEvent::CommandOutput { name, .. },
            } if BRANCHES.contains(&name.as_str()) => {
                self.copy_watch.ends();
                return;
            }
            _ => return,
        };
        let session = session.map(str::to_ascii_lowercase);
        let session = session.filter(|session| cm_proto::chat::is_session_id(session));
        let (Some(session), Some(original)) = (session, self.copy_watch.original.clone()) else {
            return;
        };
        // What `/clear` goes on in has no past to have come from anywhere.
        if session != original && !self.conversation.is_clearing() {
            let candidate = Candidate::Session(session.clone());
            let mut answer = self.opener.account_copy(&self.host, &original, candidate);
            match tokio::time::timeout(NAMED_WAIT, &mut answer).await {
                Ok(Ok(Some(copy))) => self.goes_on_in_copy(copy).await,
                Ok(_) => {}
                Err(_) => {
                    tracing::warn!(host = %self.host.id, "Linux takes long to say whether a conversation goes on in a copy");
                    // After the question it is hardly anything else, and shown as that; what is
                    // kept of the original goes along with a yes only, however late.
                    let is_likely = self.may_name_copy();
                    self.copy_watch.ends();
                    self.copy_watch.late = Some(answer);
                    if is_likely {
                        self.moves_on_to(original, session).await;
                    }
                    return;
                }
            }
        }
        if is_turn {
            self.copy_watch.ends();
        }
    }

    /// `claude` goes on in `copy`: so does the conversation, with all that is kept of it. Where
    /// it is in the copy already, or was, that alone goes along; and where it left the original
    /// for something else meanwhile, nothing does.
    async fn goes_on_in_copy(&mut self, copy: AccountCopy) {
        if self.copy_watch.original.as_ref() == Some(&copy.from) {
            self.copy_watch.ends();
        }
        let now = &self.conversation.chat().session;
        let is_there = *now == copy.session;
        let is_at_original =
            *now == copy.from && !self.conversation.is_ended() && !self.conversation.is_clearing();
        let was_there = self.chain.iter().any(|chat| chat.session == copy.session);
        if !is_there && !is_at_original && !was_there {
            return;
        }
        tracing::info!(host = %self.host.id, "the conversation goes on in its copy for this account");
        self.config.copied.push(copy.clone());
        if is_there || is_at_original {
            self.own_session = Some(copy.session.clone());
            self.reported_session = Some(copy.session.clone());
        }
        if is_at_original {
            self.host.lock().handing_over.push(copy.clone());
            self.moves_on_to(copy.from, copy.session).await;
        }
        self.after_input();
        self.carry_copies();
    }

    /// The conversation goes on in `session`, a copy of `original`, as the one it was.
    async fn moves_on_to(&mut self, original: String, session: String) {
        if let Some(switch) = &mut self.account_switch {
            switch.settled();
        }
        self.copy_watch.went = Some((original, session.clone()));
        self.feed(Input::Fact(Fact::GoesOnInCopy(session))).await;
    }

    /// Hands over what is kept of the originals of the copies this conversation went on in, once
    /// those are on disk with it.
    pub(super) fn carry_copies(&mut self) {
        if self.config.copied.is_empty() {
            return;
        }
        let known = Listed {
            cwd: Some(self.host.cwd.clone()),
            title: self.cli_title.clone(),
            is_title_custom: self.is_cli_title_custom,
        };
        let copies = self.config.copied.clone();
        let done = self
            .opener
            .carry_copies(&self.host, copies, known, self.persister.kept());
        self.copy_watch.carried = Some(done);
    }

    /// The hello of a `claude` that began in the original may come once the copy is known already:
    /// it is the copy's.
    pub(super) fn of_copy(&self, message: &mut BridgeMessage) {
        let BridgeMessage::Hello(hello) = message else {
            return;
        };
        if self.is_hello && !self.conversation.is_relaunching() {
            return;
        }
        let named = hello.session.as_deref().zip(self.copy_watch.went.as_ref());
        if named.is_some_and(|(named, (left, _))| named.eq_ignore_ascii_case(left)) {
            hello.session = Some(self.conversation.chat().session.clone());
        }
    }

    /// Titles as they are shown: a copy goes by the title of its original, whatever Claude Code
    /// calls it, for the runner and for whoever asked.
    pub(super) async fn as_shown(&mut self, message: BridgeMessage) -> BridgeMessage {
        let BridgeMessage::History(message) = message else {
            return message;
        };
        BridgeMessage::History(match message {
            HistoryMessage::SessionTitle {
                request_id,
                id,
                title: Some(title),
                is_custom,
            } => {
                let made = self.config.copied.iter().find(|copy| copy.session == id);
                let (title, is_custom) = match made {
                    // Its title is on the way with everything else.
                    Some(copy) if copy.made_title.as_ref() == Some(&title) => {
                        (self.cli_title.clone(), self.is_cli_title_custom)
                    }
                    _ => {
                        let copies = self.opener.copies(&self.host).await;
                        copies.title(&id, Some(title), is_custom)
                    }
                };
                HistoryMessage::SessionTitle {
                    request_id,
                    id,
                    title,
                    is_custom,
                }
            }
            HistoryMessage::HistoryList {
                request_id,
                mut sessions,
                is_partial,
            } => {
                let copies = self.opener.copies(&self.host).await;
                for session in &mut sessions {
                    if let Some(copy) = copies.get(&session.id)
                        && crate::conversations::is_made_title(copy, &session.title)
                    {
                        let title = copy.title.clone();
                        session.title = title.unwrap_or_else(|| session.prompt.clone());
                    }
                }
                HistoryMessage::HistoryList {
                    request_id,
                    sessions,
                    is_partial,
                }
            }
            message => message,
        })
    }
}

#[cfg(test)]
mod tests;
