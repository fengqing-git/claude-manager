//! How often a conversation and its sub-session with another agent go back and forth with nobody
//! of the person's in between: each message one sends and each report that comes back counts,
//! and after ten the next waits for the person, whom a card in the conversation the sub-session
//! was started from asks (`exchange_card.rs`). What the person says in either of the two starts
//! the count anew and lets go what waits. Nothing else of either waits for it, no other
//! sub-session either, and two conversations with the same agent know none of this. What is
//! kept of it (`pairs.rs`) outlasts a restart, whose cards go up again as they were.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_chat::conversation::{CommandRefused, OwnCard};
use cm_chat_proto::{
    CardAnswer, CardState, ChatAction, ChatCommand, ChatCommandResult, ChatItem, ItemBody,
    SendWhen, Timestamp, ViewerRequest,
};
use cm_model::Provider;
use cm_proto::ApiError;
use tokio::sync::{mpsc, oneshot};
use tokio::task::JoinHandle;

use super::exchange_card::{self, Choice};
use super::model::{Report, SessionStatus, TurnOutcome, report_message};
use super::outbox::Parcel;
use super::pairs::{self, Asking, Pair, Pairs, Standing};
use super::{SubSessions, Turn, delivery, family};
use crate::chat::handlers::check;
use crate::chat::runners::RunnerStatus;
use crate::chat::service::{ChatService, Live, ended, refused};
use crate::chat::viewers::Viewer;

/// Beside the outboxes: the pairs of each conversation, by its session.
pub(super) const KEPT_FOLDER: &str = "exchanges";

/// The pairs of one conversation and its sub-sessions with other agents.
pub(super) struct Exchanges {
    pairs: Pairs,
    /// The session they are kept under.
    kept_as: String,
    /// The log their cards went up in, by its epoch: another has none of them yet.
    shown_in: Option<String>,
}

/// For the log of one conversation, in the order it was told.
pub(super) enum Put {
    Card(Box<OwnCard>),
    /// All before it is in the log.
    Done(oneshot::Sender<()>),
}

/// What becomes of a message for a sub-session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fate {
    Sent,
    /// Until the person says that the two go on.
    Held,
    /// The person said to stop here.
    Stopped,
    /// Too much waits there already.
    NoRoom,
}

/// How a conversation may know one of its sub-sessions, besides its id.
#[derive(Clone, Copy)]
pub(super) struct Known<'a> {
    pub(super) agent: Provider,
    /// The id it was told to have started under, till its server gave it one.
    pub(super) stand_in: Option<&'a str>,
}

impl<'a> Known<'a> {
    pub(super) fn of(live: &'a Live) -> Self {
        Self {
            agent: live.host.provider,
            stand_in: live.stand_in.as_ref().map(|chat| &*chat.session),
        }
    }
}

/// Whether the two are with different agents: only between those is anything counted.
pub(super) fn is_between(one: &Live, other: &Live) -> bool {
    one.host.provider != other.host.provider
}

fn kept_in(live: &Live) -> Option<PathBuf> {
    Some(delivery::kept_in(live)?.join(KEPT_FOLDER))
}

/// The pairs of `parent` are read back, the first time they are asked for.
fn read_back(rules: &SubSessions, _turn: &Turn<'_>, parent: &Live) {
    let host = &parent.host.id;
    if rules.lock().exchanges.contains_key(host) {
        return;
    }
    let session = parent.chat().session;
    let pairs = kept_in(parent)
        .map(|folder| pairs::load(&folder, &session))
        .unwrap_or_default();
    let kept = Exchanges {
        pairs,
        kept_as: session,
        shown_in: None,
    };
    rules.lock().exchanges.insert(host.clone(), kept);
}

/// Changes the pairs of `parent` and keeps them. A card that asks no more is left as `settled`,
/// and one that asks from now on goes up.
fn change<T>(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Arc<Live>,
    settled: &CardState,
    apply: impl FnOnce(&mut Pairs) -> T,
) -> T {
    read_back(rules, turn, parent);
    let host = &parent.host.id;
    // Changed in its turn alone, so what is read here is still so below.
    let before = {
        let state = rules.lock();
        let kept = state.exchanges.get(host);
        kept.map(|kept| kept.pairs.clone()).unwrap_or_default()
    };
    let mut pairs = before.clone();
    let made = apply(&mut pairs);
    pairs.retain(|_, pair| *pair != Pair::default());
    if pairs == before {
        return made;
    }
    let is_card_of = |pairs: &Pairs, card: &str| {
        let mut asking = pairs.values().filter_map(Pair::asking);
        asking.any(|asking| asking.card == card)
    };
    let is_asked_anew = pairs
        .values()
        .filter_map(Pair::asking)
        .any(|asking| !is_card_of(&before, &asking.card));
    let kept_as = {
        let mut state = rules.lock();
        state.exchanges.get_mut(host).map(|kept| {
            if before.is_empty() {
                // It may have got its id since it was asked for them.
                kept.kept_as = parent.chat().session;
            }
            kept.pairs = pairs.clone();
            if is_asked_anew {
                kept.shown_in = None;
            }
            kept.kept_as.clone()
        })
    };
    if let (Some(folder), Some(session)) = (kept_in(parent), kept_as) {
        pairs::save(&folder, &session, &pairs);
    }
    for asking in before.values().filter_map(Pair::asking) {
        if !is_card_of(&pairs, &asking.card) {
            let card = exchange_card::card_of(parent.host.provider, asking, settled.clone());
            put(rules, parent, Put::Card(Box::new(card)));
        }
    }
    let now = parent.runner.status().borrow().clone();
    show(rules, parent, &now);
    made
}

/// Every card that asks is in the log `parent` has now, which it is told once.
fn show(rules: &SubSessions, parent: &Arc<Live>, now: &RunnerStatus) {
    if !now.is_linked || now.ended.is_some() {
        return;
    }
    let cards: Vec<OwnCard> = {
        let mut state = rules.lock();
        let Some(kept) = state.exchanges.get_mut(&parent.host.id) else {
            return;
        };
        if kept.shown_in.as_ref() == Some(&now.epoch) {
            return;
        }
        kept.shown_in = Some(now.epoch.clone());
        let asking = kept.pairs.values().filter_map(Pair::asking);
        asking
            .map(|asking| exchange_card::card_of(parent.host.provider, asking, CardState::Pending))
            .collect()
    };
    for card in cards {
        put(rules, parent, Put::Card(Box::new(card)));
    }
}

fn put(rules: &SubSessions, live: &Arc<Live>, what: Put) {
    let mut state = rules.lock();
    let cards = state.cards.entry(live.host.id.clone()).or_insert_with(|| {
        let (cards, told) = mpsc::unbounded_channel();
        tokio::spawn(put_in_turn(Arc::clone(live), told));
        cards
    });
    if cards.send(what).is_err() {
        tracing::warn!(host = %live.host.id, "a card about two conversations found no one to put it up");
    }
}

/// Puts up and settles `live`'s cards one after another until the conversation is forgotten.
async fn put_in_turn(live: Arc<Live>, mut told: mpsc::UnboundedReceiver<Put>) {
    while let Some(what) = told.recv().await {
        match what {
            Put::Card(card) => {
                if live.runner.own_card(*card).await.is_err() {
                    tracing::info!(host = %live.host.id, "a card about two conversations came to one that is over");
                }
            }
            Put::Done(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// What is kept of a conversation and `child`, which it may have known by a stand-in's id.
fn pair_of<'a>(pairs: &'a mut Pairs, child: &Live, status: &RunnerStatus) -> &'a mut Pair {
    pair_known(pairs, family::sub_session_id(status), Known::of(child))
}

fn pair_known<'a>(pairs: &'a mut Pairs, id: String, known: Known<'_>) -> &'a mut Pair {
    if let Some(stand_in) = known.stand_in
        && stand_in != id
        && let Some(pair) = pairs.remove(stand_in)
    {
        pairs.entry(id.clone()).or_insert(pair);
    }
    pairs.entry(id).or_default()
}

/// The person is asked whether the two go on, unless they were or said to stop.
fn ask(pair: &mut Pair, title: &str, agent: Provider) {
    if pair.standing == Standing::Going {
        pair.standing = Standing::Asking(Asking {
            card: exchange_card::new_id(),
            title: title.to_owned(),
            agent,
        });
    }
}

/// Hands on what `pair` holds, to whom it is for; what cannot go yet stays held. Gives back the
/// sub-session while it is open, also where it was put under another since: not what it went on
/// from, which goes by its id too.
fn let_go(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Live,
    children: &[(Arc<Live>, RunnerStatus)],
    (id, pair): (&String, &mut Pair),
) -> Option<(Arc<Live>, RunnerStatus)> {
    let child = family::find(children, id).cloned().or_else(|| {
        let (service, instance) = (rules.service()?, parent.host.instance);
        let session = family::session_now(&service, instance, id);
        let child = family::running(&service, instance, &session)?;
        let status = child.runner.status().borrow().clone();
        let above = parent.chat().session;
        let is_of_another = family::has_another_under(&service, &child, &status, &above);
        (!is_of_another).then_some((child, status))
    });
    let held = std::mem::take(&mut pair.held);
    pair.held = held
        .into_iter()
        .filter(|parcel| {
            let to = match parcel {
                Parcel::Report { .. } => Some(parent),
                Parcel::Message { .. } => child.as_ref().map(|(child, _)| &**child),
            };
            !to.is_some_and(|to| delivery::put(rules, turn, to, parcel.clone()))
        })
        .collect();
    child
}

/// The two go on, from what was held: it is all that counts. Where the person was asked and the
/// sub-session closed meanwhile, the other hears that its message waits for that to be opened.
fn go_on(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Live,
    children: &[(Arc<Live>, RunnerStatus)],
    (id, pair): (&String, &mut Pair),
) {
    let is_message = |parcel: &Parcel| matches!(parcel, Parcel::Message { .. });
    let has_message = pair.held.iter().any(is_message);
    let was = std::mem::take(&mut pair.standing);
    pair.count = 0;
    for _ in 0..pair.held.len() {
        pair.went();
    }
    let child = let_go(rules, turn, parent, children, (id, pair));
    if let Standing::Asking(asked) = was
        && has_message
        && child.is_none_or(|(_, status)| status.ended.is_some())
    {
        let report = Report {
            id: id.clone(),
            title: asked.title,
            outcome: TurnOutcome::Closed,
            reply: String::new(),
            switch: None,
            agent: Some(asked.agent),
            at: None,
        };
        // Apart from its last report, whose place it would take.
        let text = report_message(&[report]);
        delivery::put(rules, turn, parent, Parcel::Message { text });
    }
}

/// The sub-session `child` was started: its brief is the first the two say to each other.
pub(super) fn begin(rules: &SubSessions, parent: &Arc<Live>, child: &Live) {
    if !is_between(parent, child) {
        return;
    }
    let status = child.runner.status().borrow().clone();
    let turn = rules.keep_in_turn();
    change(rules, &turn, parent, &CardState::Cancelled, |pairs| {
        pair_of(pairs, child, &status).went();
    });
}

/// `text` for `child`, from the conversation it was started from.
pub(super) fn send(
    rules: &SubSessions,
    parent: &Arc<Live>,
    child: &Live,
    status: &RunnerStatus,
    text: String,
) -> Fate {
    let turn = rules.keep_in_turn();
    change(rules, &turn, parent, &CardState::Cancelled, |pairs| {
        let pair = pair_of(pairs, child, status);
        if pair.standing == Standing::Stopped {
            return Fate::Stopped;
        }
        let parcel = Parcel::Message { text };
        if pair.may_go() {
            if !delivery::put(rules, &turn, child, parcel) {
                return Fate::NoRoom;
            }
            pair.went();
            return Fate::Sent;
        }
        if !pair.hold(parcel) {
            return Fate::NoRoom;
        }
        let title = family::title_of(child, status);
        ask(pair, &title, child.host.provider);
        Fate::Held
    })
}

/// Whether `outcome` is news of a sub-session's end, or of the person's own hand, or that it waits
/// for them: nothing the two could go on for by themselves.
fn is_news(outcome: TurnOutcome) -> bool {
    use TurnOutcome::{Aborted, AsksKey, ByPerson, Closed, Cut, Stuck, Unstarted, Waiting};
    let is_theirs = matches!(outcome, Aborted | ByPerson | Closed | Cut);
    is_theirs || outcome.is_broken() || matches!(outcome, AsksKey | Stuck | Unstarted | Waiting)
}

/// `report` of one of `parent`'s sub-sessions; false when too much waits there already.
pub(super) fn report(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Arc<Live>,
    known: Known<'_>,
    mut report: Report,
) -> bool {
    if parent.host.provider == known.agent {
        report.agent = None;
        return delivery::put(rules, turn, parent, Parcel::Report { report });
    }
    report.agent = Some(known.agent);
    // It takes the place of one the conversation has not heard yet.
    let is_instead = delivery::has_report_of(rules, parent, &report.id);
    change(rules, turn, parent, &CardState::Cancelled, |pairs| {
        let pair = pair_known(pairs, report.id.clone(), known);
        if !is_instead && !is_news(report.outcome) && !pair.may_go() {
            ask(pair, &report.title, known.agent);
            return pair.hold(Parcel::Report { report });
        }
        if let Some(older) = pair.take_report() {
            report.switch = report.switch.take().or(older.switch);
        }
        if !is_instead {
            pair.went();
        }
        delivery::put(rules, turn, parent, Parcel::Report { report })
    })
}

/// The same of a report that waited at another conversation until now. Where `parent` has yet to
/// hear one of the same sub-session, that of the later turn counts, and tells what the other alone
/// would have of a switch; of two that cannot be told apart, this one.
pub(super) fn report_late(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Arc<Live>,
    known: Known<'_>,
    late: Report,
) -> bool {
    let outdoes = |parcels: &mut Vec<Parcel>| {
        let mut waiting = parcels.iter_mut();
        waiting.any(|parcel| match parcel {
            // None is before any.
            Parcel::Report { report } if report.id == late.id && report.at > late.at => {
                report.switch = report.switch.take().or_else(|| late.switch.clone());
                true
            }
            Parcel::Report { .. } | Parcel::Message { .. } => false,
        })
    };
    let is_held = |pairs: &mut Pairs| {
        let pair = pairs.get_mut(&late.id);
        pair.is_some_and(|pair| outdoes(&mut pair.held))
    };
    delivery::change_in(rules, turn, parent, outdoes)
        || change(rules, turn, parent, &CardState::Cancelled, is_held)
        || report(rules, turn, parent, known, late.clone())
}

/// What was held between a conversation and a sub-session that is its own no more.
#[derive(Default)]
pub(super) struct Held {
    pub(super) report: Option<Report>,
    /// For the sub-session.
    pub(super) messages: Vec<Parcel>,
}

/// `child` is `parent`'s sub-session no more: nothing is counted between the two, nobody is asked
/// whether they go on, and what was held is handed back.
pub(super) fn parted(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Arc<Live>,
    child: &Live,
    status: &RunnerStatus,
) -> Held {
    if !is_between(parent, child) {
        return Held::default();
    }
    change(rules, turn, parent, &CardState::Cancelled, |pairs| {
        let mut pair = std::mem::take(pair_of(pairs, child, status));
        Held {
            report: pair.take_report(),
            messages: pair.held,
        }
    })
}

/// The same of the conversation `former`, which nothing runs, as `folder` keeps it.
pub(super) fn parted_from_closed(
    folder: &Path,
    former: &str,
    child: &Live,
    status: &RunnerStatus,
) -> Held {
    let folder = folder.join(KEPT_FOLDER);
    let mut pairs = pairs::load(&folder, former);
    let had = pairs.len();
    let mut pair = std::mem::take(pair_of(&mut pairs, child, status));
    pairs.retain(|_, pair| *pair != Pair::default());
    if pairs.len() < had {
        pairs::save(&folder, former, &pairs);
    }
    Held {
        report: pair.take_report(),
        messages: pair.held,
    }
}

/// The conversation `live` was started from, where that is with another agent.
fn parent_of(service: &ChatService, live: &Live, status: &RunnerStatus) -> Option<Arc<Live>> {
    family::parent_of(service, live, status).filter(|parent| is_between(parent, live))
}

/// `live` is followed from now on: what is kept of it and its sub-sessions is read back, what
/// was let go already goes to whoever is there now, also what one holds that it was under before,
/// and the cards go up.
pub(super) fn opened(rules: &SubSessions, live: &Arc<Live>) {
    let Some(service) = rules.service() else {
        return;
    };
    let status = live.runner.status().borrow().clone();
    let turn = rules.keep_in_turn();
    read_back(rules, &turn, live);
    let parent = parent_of(&service, live, &status);
    let lives = service.lives();
    let others = lives
        .iter()
        .filter(|it| it.host.instance == live.host.instance && !it.is_teams());
    for parent in parent.iter().chain([live]).chain(others) {
        read_back(rules, &turn, parent);
        let is_due = |pair: &Pair| pair.standing == Standing::Going && !pair.held.is_empty();
        let has_due = {
            let state = rules.lock();
            let kept = state.exchanges.get(&parent.host.id);
            kept.is_some_and(|kept| kept.pairs.values().any(is_due))
        };
        if has_due {
            let children = family::children(&service, parent);
            change(rules, &turn, parent, &CardState::Cancelled, |pairs| {
                for (id, pair) in pairs.iter_mut().filter(|(_, pair)| is_due(pair)) {
                    let_go(rules, &turn, parent, &children, (id, pair));
                }
            });
        }
    }
    show(rules, live, &status);
}

/// `parent` keeps nothing any more of the sub-sessions of its that were deleted.
pub(super) fn part(
    rules: &SubSessions,
    turn: &Turn<'_>,
    parent: &Arc<Live>,
    is_gone: &impl Fn(&str) -> bool,
) {
    let has_any = {
        let state = rules.lock();
        let kept = state.exchanges.get(&parent.host.id);
        kept.is_some_and(|kept| kept.pairs.keys().any(|id| is_gone(id)))
    };
    if has_any {
        change(rules, turn, parent, &CardState::Cancelled, |pairs| {
            pairs.retain(|id, _| !is_gone(id));
        });
    }
}

/// The status of `live` changed: what is kept goes with it to another session, and its cards to
/// another log.
pub(super) fn changed(rules: &SubSessions, live: &Arc<Live>, now: &RunnerStatus) {
    let is_moved = {
        let state = rules.lock();
        let kept = state.exchanges.get(&live.host.id);
        let Some(kept) = kept.filter(|kept| !kept.pairs.is_empty()) else {
            return;
        };
        kept.kept_as != now.chat.session
    };
    if is_moved {
        let _turn = rules.keep_in_turn();
        let moved = {
            let mut state = rules.lock();
            state.exchanges.get_mut(&live.host.id).map(|kept| {
                let from = std::mem::replace(&mut kept.kept_as, now.chat.session.clone());
                (from, kept.pairs.clone())
            })
        };
        if let (Some(folder), Some((from, pairs))) = (kept_in(live), moved) {
            pairs::save(&folder, &now.chat.session, &pairs);
            pairs::save(&folder, &from, &Pairs::new());
        }
    }
    show(rules, live, now);
}

/// How `former` stood with its sub-sessions, as `folder` keeps it, is how `session` does from now
/// on, which `live` runs if anything does.
pub(super) fn carry(
    rules: &SubSessions,
    turn: &Turn<'_>,
    live: Option<&Arc<Live>>,
    folder: &Path,
    (former, session): (&str, &str),
) {
    let folder = folder.join(KEPT_FOLDER);
    let left = pairs::load(&folder, former);
    if left.is_empty() {
        return;
    }
    change_kept(rules, turn, live, (&folder, session), |pairs| {
        for (id, pair) in left {
            pairs.entry(id).or_insert(pair);
        }
    });
    pairs::save(&folder, former, &Pairs::new());
}

/// The sub-session that `parent` knew as `former` is known to it as `session` from now on.
pub(super) fn rename(
    rules: &SubSessions,
    turn: &Turn<'_>,
    running: Option<&Arc<Live>>,
    (folder, parent): (&Path, &str),
    (former, session): (&str, &str),
) {
    let kept = (&*folder.join(KEPT_FOLDER), parent);
    change_kept(rules, turn, running, kept, |pairs| {
        if let Some(pair) = pairs.remove(former) {
            pairs.entry(session.to_owned()).or_insert(pair);
        }
    });
}

/// Changes the pairs of conversation `session`: those `live` has, or while nothing runs it, the
/// ones `folder` keeps.
fn change_kept(
    rules: &SubSessions,
    turn: &Turn<'_>,
    live: Option<&Arc<Live>>,
    (folder, session): (&Path, &str),
    apply: impl FnOnce(&mut Pairs),
) {
    if let Some(live) = live {
        change(rules, turn, live, &CardState::Cancelled, apply);
        return;
    }
    let before = pairs::load(folder, session);
    let mut pairs = before.clone();
    apply(&mut pairs);
    if pairs != before {
        pairs::save(folder, session, &pairs);
    }
}

/// The person said something in `live`: it and its sub-sessions with other agents go on, and
/// so do it and the conversation it was started from.
pub(super) fn spoke(rules: &SubSessions, live: &Arc<Live>) {
    let Some(service) = rules.service() else {
        return;
    };
    let status = live.runner.status().borrow().clone();
    let turn = rules.keep_in_turn();
    let children = family::children(&service, live);
    change(rules, &turn, live, &CardState::Cancelled, |pairs| {
        for pair in pairs.iter_mut() {
            go_on(rules, &turn, live, &children, pair);
        }
    });
    if let Some(parent) = parent_of(&service, live, &status) {
        let children = family::children(&service, &parent);
        let id = family::sub_session_id(&status);
        change(rules, &turn, &parent, &CardState::Cancelled, |pairs| {
            let pair = pair_of(pairs, live, &status);
            go_on(rules, &turn, &parent, &children, (&id, pair));
        });
    }
}

/// How `child` stands with the conversation it was started from, where the person has yet to
/// say that the two go on, and how many messages wait for that.
pub(super) fn standing_of(
    rules: &SubSessions,
    parent: &Live,
    status: &RunnerStatus,
) -> Option<(&'static str, usize)> {
    let state = rules.lock();
    let pairs = &state.exchanges.get(&parent.host.id)?.pairs;
    let pair = pairs.get(&family::sub_session_id(status))?;
    let words = match pair.standing {
        Standing::Going => return None,
        Standing::Asking(_) => SessionStatus::Waiting.words(),
        Standing::Stopped => "stopped by the person",
    };
    let messages = pair.held.iter();
    let messages = messages.filter(|parcel| matches!(parcel, Parcel::Message { .. }));
    Some((words, messages.count()))
}

fn is_waiting(item: &ChatItem) -> bool {
    matches!(&item.body, ItemBody::Card(card) if card.state == CardState::Pending)
}

/// Does what the person made of `card`; false when it asked no more.
fn settle(
    rules: &SubSessions,
    live: &Arc<Live>,
    card: &str,
    choice: &Choice,
    settled: &CardState,
) -> bool {
    let Some(service) = rules.service() else {
        return false;
    };
    let turn = rules.keep_in_turn();
    let children = family::children(&service, live);
    change(rules, &turn, live, settled, |pairs| {
        let is_it = |pair: &Pair| pair.asking().is_some_and(|asking| asking.card == card);
        let Some((id, pair)) = pairs.iter_mut().find(|(_, pair)| is_it(pair)) else {
            return false;
        };
        match choice {
            Choice::StopHere => pair.standing = Standing::Stopped,
            Choice::GoOn | Choice::Words(_) => {
                go_on(rules, &turn, live, &children, (id, pair));
            }
        }
        true
    })
}

/// Sends the person's own words, given as an answer, as they would have. A task of its own: what
/// a conversation is sent may be an answer again.
fn say(
    service: Arc<ChatService>,
    viewer: Viewer,
    command: ChatCommand,
) -> JoinHandle<Result<ChatCommandResult, ApiError>> {
    tokio::spawn(async move { service.command(&viewer, command).await })
}

/// `chat.command`'s answer to one of these cards: the first one counts, and only the person's.
pub(super) async fn answer(
    rules: &SubSessions,
    live: &Arc<Live>,
    viewer: &Viewer,
    command: &ChatCommand,
    (card, answer): (&str, &CardAnswer),
) -> Result<ChatCommandResult, ApiError> {
    let shown = || async { live.runner.item(card.to_owned()).await.ok().flatten() };
    let Some(item) = shown().await else {
        return Err(refused(CommandRefused::NoCard));
    };
    if !is_waiting(&item) {
        return Ok(ChatCommandResult::AlreadyAnswered { item });
    }
    if !viewer.is_person() {
        return Err(refused(CommandRefused::NotOffered));
    }
    let Some(choice) = exchange_card::choice_of(answer) else {
        return Err(refused(CommandRefused::AnswerMismatch));
    };
    let words = match &choice {
        Choice::GoOn | Choice::StopHere => None,
        Choice::Words(words) => {
            let words = ChatCommand {
                chat: live.chat(),
                key: format!("own-said-{}", uuid::Uuid::new_v4().simple()),
                action: ChatAction::Send {
                    text: words.clone(),
                    images: Vec::new(),
                    when: SendWhen::Queue,
                },
                viewer: command.viewer.clone(),
            };
            check(words.validate())?;
            check(words.check_rights(&viewer.capabilities))?;
            Some(words)
        }
    };
    if live.runner.status().borrow().ended.is_some() {
        return Err(ended());
    }
    let settled = CardState::Answered {
        answer: answer.clone(),
        by: viewer.kind(),
        at: Timestamp::now(),
        viewer: Some(viewer.reference()),
        label: None,
    };
    let is_first = settle(rules, live, card, &choice, &settled);
    // As the engines answer: the card shows it by the time the one who answered hears.
    let (done, told) = oneshot::channel();
    put(rules, live, Put::Done(done));
    let _ = told.await;
    if !is_first {
        return match shown().await {
            Some(item) => Ok(ChatCommandResult::AlreadyAnswered { item }),
            None => Err(refused(CommandRefused::NoCard)),
        };
    }
    if let (Some(words), Some(service)) = (words, rules.service()) {
        let said = say(service, viewer.clone(), words).await;
        said.unwrap_or_else(|_| Err(ended()))?;
    }
    Ok(ChatCommandResult::Done)
}
