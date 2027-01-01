//! What works on this computer now, read from what the
//! subsystem's task already holds: the open conversations' list entries, 協作 as it stands and
//! whether the person at the computer looks at a conversation. Only the few items a summary
//! lists are read further: their conversations' state once, and their goals' working tasks.
//!
//! What needs the person comes first, in one of two orders ([`Audience`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use cm_chat_proto::{
    ChatListEntry, ChatNeed, ChatRef, ConversationState, PermissionModeId, Provider,
};
use cm_proto::{CrewActivityKind, CrewGoal, CrewGoalState, CrewTask};
use cm_remote::PushCrewNeed;
use cm_remote::api::KnownProviders;
use cm_remote::live::{LiveItemKind, LiveNeedKind, LivePhase, LiveStep, LiveStepKind};
use tokio::time::Instant;

use super::Audience;
use super::pace::Said;
use super::stretch::{ItemKey, Ranked, Stretch, Titled};
use crate::remote::api::whose::hears_of;
use crate::remote::api::{ChatState, Machine, gate};
use crate::remote::crew::view::{View, need_of};
use crate::remote::list::names::ChatTitles;
use crate::remote::list::words::Language;
use crate::remote::push::crew::{CrewPolicy, Subject};
use crate::remote::push::crew_said::{
    CommandAsked, DECISION, THREAD, about_code, about_task, decision_need, decision_of, goal_need,
    task_need,
};
use crate::remote::push::{CONVERSATION, Desk, about_need, about_question, allow, policy};

/// How much of a title or a step is kept before the summary cuts it to its own limit.
const TEXT_BYTES: usize = 256;

/// What the summaries are built from: the same for every phone but the words in its language.
#[derive(Clone, Default)]
pub(crate) struct LiveInputs {
    pub(crate) phase: LivePhase,
    pub(crate) name: String,
    pub(crate) items: Vec<LiveInput>,
    /// Items at work left out of `items`.
    pub(crate) others: u16,
    pub(crate) done: u16,
    pub(crate) finished: Option<Titled>,
    /// What the phones are told that know fewer agents, where there is an account they do not
    /// hear of.
    pub(crate) less: BTreeMap<KnownProviders, LiveInputs>,
}

impl LiveInputs {
    /// `phase` with nothing at work.
    pub(crate) fn quiet(phase: LivePhase, name: &str, stretch: &Stretch) -> Self {
        Self {
            phase,
            name: name.to_owned(),
            done: stretch.done(),
            finished: stretch.finished().cloned(),
            ..Self::default()
        }
    }

    /// What the server is told of the phones that are told this.
    pub(crate) fn said(&self) -> Said {
        Said {
            active: self.phase == LivePhase::Run,
            urgent: self.items.iter().any(|item| item.is_you),
        }
    }

    /// What a phone that knows `known` is told of it.
    pub(crate) fn told_to(&self, known: KnownProviders) -> &Self {
        self.less.get(&known).unwrap_or(self)
    }

    /// What needs the person first of all that is told.
    pub(crate) fn top(&self) -> Option<&NeedInput> {
        self.items.iter().find_map(|item| item.need.as_ref())
    }

    /// The same with nothing that needs the person any more.
    pub(crate) fn without_needs(mut self) -> Self {
        for item in &mut self.items {
            item.is_you = false;
            item.need = None;
            if let Some([needs_you, ..]) = &mut item.counts {
                *needs_you = 0;
            }
        }
        let less = self.less.into_iter();
        self.less = less
            .map(|(known, inputs)| (known, inputs.without_needs()))
            .collect();
        self
    }
}

/// Who needs the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asker {
    Chat(ChatRef),
    Crew(Subject),
}

/// Something that needs the person, and since when as the notifications' policies have it;
/// `None` for what did before the daemon started, or what they know nothing of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Top {
    pub(crate) asker: Asker,
    pub(crate) since: Option<Instant>,
}

#[derive(Clone)]
pub(crate) struct LiveInput {
    pub(crate) kind: LiveItemKind,
    /// Whose conversation it is; 協作 is said to be nobody's.
    pub(crate) provider: Provider,
    pub(crate) is_you: bool,
    /// When it began working, in Unix seconds.
    pub(crate) since: u64,
    pub(crate) title: Titled,
    pub(crate) account: Option<String>,
    pub(crate) counts: Option<[u32; 5]>,
    pub(crate) step: Option<LiveStep>,
    pub(crate) route: Option<String>,
    /// With `is_you`.
    pub(crate) need: Option<NeedInput>,
}

#[derive(Clone)]
pub(crate) struct NeedInput {
    pub(crate) top: Top,
    /// What its notification is about ([`crate::remote::push::Ringing`]).
    pub(crate) about: String,
    pub(crate) kind: LiveNeedKind,
    pub(crate) crew: Option<u8>,
    /// The collapse tag of the notifications about it.
    pub(crate) tag: Option<String>,
    /// A conversation's account and its own UUID, lower case with hyphens.
    pub(crate) chat: Option<(String, String)>,
    /// A conversation's card as it waits now: what an answer names.
    pub(crate) card: Option<CardInput>,
    /// The command a member asks to run, with [`PushCrewNeed::Command`].
    pub(crate) command: Option<CommandInput>,
}

#[derive(Clone)]
pub(crate) struct CommandInput {
    pub(crate) task: String,
    pub(crate) question: String,
    /// Whose the member is.
    pub(crate) provider: Provider,
    /// A phone reads all of it, so that it may decide.
    pub(crate) is_decided_away: bool,
}

#[derive(Clone)]
pub(crate) struct CardInput {
    pub(crate) id: String,
    pub(crate) mode: PermissionModeId,
    /// Its tool and its command are all there is to know before allowing it.
    pub(crate) is_plain: bool,
}

/// What the subsystem's task holds that tells what works.
#[derive(Clone, Copy)]
pub(crate) struct Sources<'a> {
    pub(crate) entries: &'a HashMap<ChatRef, ChatListEntry>,
    pub(crate) desk: &'a dyn Desk,
    pub(crate) crew: Option<&'a View>,
    pub(crate) titles: &'a Arc<ChatTitles>,
    pub(crate) machine: &'a dyn Machine,
    /// The phones' languages, for the conversations' titles.
    pub(crate) languages: &'a [Language],
    pub(crate) chat_tag: &'a dyn Fn(&ChatRef) -> Option<String>,
    pub(crate) crew_tag: &'a dyn Fn(&Subject) -> Option<String>,
    /// Without the accounts that phones which know only these do not hear of, as if they were
    /// not there.
    pub(crate) known: KnownProviders,
    /// When what needs the person was told, and since when it does.
    pub(crate) policy: &'a policy::Policy,
    pub(crate) crew_policy: &'a CrewPolicy,
    pub(crate) audience: Audience,
}

impl Sources<'_> {
    fn since(&self, asker: &Asker) -> Option<Instant> {
        match asker {
            Asker::Chat(chat) => self.policy.since(chat),
            Asker::Crew(subject) => self.crew_policy.since(subject),
        }
    }

    /// Whether `told` still needs the person for what it did.
    pub(crate) fn still_stands(&self, told: &Top) -> bool {
        let needs = match &told.asker {
            Asker::Chat(chat) => self.policy.still_needs(chat),
            Asker::Crew(subject) => self.crew_policy.still_holds(subject),
        };
        needs && self.since(&told.asker) == told.since
    }

    pub(crate) fn tag(&self, asker: &Asker) -> Option<String> {
        match asker {
            Asker::Chat(chat) => (self.chat_tag)(chat),
            Asker::Crew(subject) => (self.crew_tag)(subject),
        }
    }
}

/// One item at work.
pub(crate) struct Found {
    pub(crate) key: ItemKey,
    pub(crate) needs: bool,
    /// For [`Audience::Quick`], whether any of what it needs the person for was told; `None`
    /// where the notifications' policies do not know, so that only time tells.
    pub(crate) is_told: Option<bool>,
    pub(crate) title: Titled,
    source: Source,
}

impl Found {
    fn is_goal(&self) -> bool {
        matches!(self.source, Source::Goal(..))
    }

    /// What of it needs the person first.
    fn top(&self, sources: &Sources<'_>) -> Top {
        let asker = match &self.source {
            Source::Chat(entry) => Asker::Chat(entry.chat.clone()),
            Source::Goal(goal, tasks) => Asker::Crew(match sources.audience {
                Audience::Usual => tasks.first().map_or_else(
                    || Subject::Goal(goal.id.clone()),
                    |task| Subject::Task(task.id.clone()),
                ),
                Audience::Quick => newest_told(goal, tasks, sources.crew_policy)
                    .unwrap_or_else(|| Subject::Goal(goal.id.clone())),
            }),
        };
        let since = sources.since(&asker);
        Top { asker, since }
    }
}

enum Source {
    Chat(Box<ChatListEntry>),
    /// With its tasks that need the person, the longest waiting first.
    Goal(Box<CrewGoal>, Vec<CrewTask>),
}

/// Whatever of the goal needs the person as the notifications have it, in no order.
fn asking<'a>(
    goal: &'a CrewGoal,
    tasks: &'a [CrewTask],
    policy: &'a CrewPolicy,
) -> impl Iterator<Item = Subject> + 'a {
    let id = || goal.id.clone();
    [
        Subject::Goal(id()),
        Subject::Decision(id()),
        Subject::Thread(id()),
    ]
    .into_iter()
    .chain(tasks.iter().map(|task| Subject::Task(task.id.clone())))
    .filter(move |subject| policy.still_holds(subject))
}

fn newest_told(goal: &CrewGoal, tasks: &[CrewTask], policy: &CrewPolicy) -> Option<Subject> {
    asking(goal, tasks, policy)
        .filter(|subject| !policy.will_tell(subject))
        .max_by_key(|subject| policy.since(subject))
}

/// Everything at work now, in the order a summary lists it: what needs the person first, then
/// goals, then the newest; the stretch of work brought up to date. For [`Audience::Quick`] what
/// came to need the person last is before the others.
pub(crate) fn gather(
    sources: &Sources<'_>,
    stretch: &mut Stretch,
    now: Instant,
    wall: u64,
) -> Vec<Ranked> {
    let mut found = Vec::new();
    let mut hidden = Vec::new();
    for entry in sources.entries.values() {
        if entry.is_headless || entry.parent.is_some() {
            continue;
        }
        if sources.known != KnownProviders::ALL
            && !hears_of(sources.machine, entry.chat.instance, sources.known)
        {
            continue;
        }
        let needs = policy::needs(entry.state, entry.need.as_ref());
        if !needs && entry.state != ConversationState::Replying {
            continue;
        }
        let key = ItemKey::Chat(entry.chat.clone());
        // Someone at the computer looks at it: the phone needs to hear only of what needs them.
        if !needs && sources.desk.is_watching(&entry.chat) {
            hidden.push(key);
            continue;
        }
        let titles = sources
            .languages
            .iter()
            .map(|language| (*language, sources.titles.title(entry, *language)))
            .collect();
        let is_told = (sources.audience == Audience::Quick)
            .then(|| needs && !sources.policy.will_tell(&entry.chat));
        found.push(Found {
            key,
            needs,
            is_told,
            title: Titled::ByLanguage(titles),
            source: Source::Chat(Box::new(entry.clone())),
        });
    }
    if let Some(view) = sources.crew {
        found.extend(goals(view, sources));
    }
    let mut ranked = stretch.update(found, &hidden, now, wall);
    for item in &mut ranked {
        item.top = item.is_you.then(|| item.found.top(sources));
    }
    match sources.audience {
        Audience::Usual => ranked
            .sort_by_key(|item| std::cmp::Reverse((item.is_you, item.found.is_goal(), item.since))),
        Audience::Quick => ranked.sort_by_key(|item| {
            let asked = item.top.as_ref().and_then(|top| top.since);
            std::cmp::Reverse((item.is_you, asked, item.found.is_goal(), item.since))
        }),
    }
    ranked
}

fn goals(view: &View, sources: &Sources<'_>) -> Vec<Found> {
    let needing = view.crew.needing_person();
    let mut found = Vec::new();
    for project in view.crew.projects() {
        for goal in view.crew.goals(&project.id).unwrap_or_default() {
            if goal.is_archived {
                continue;
            }
            let tasks: Vec<CrewTask> = needing
                .iter()
                .filter(|task| task.goal == goal.id)
                .cloned()
                .collect();
            // Of each thing it asks, whether that was told.
            let asked: Vec<bool> = match sources.audience {
                Audience::Usual => Vec::new(),
                Audience::Quick => asking(&goal, &tasks, sources.crew_policy)
                    .map(|subject| !sources.crew_policy.will_tell(&subject))
                    .collect(),
            };
            let needs = goal.counts.needs_you > 0
                || need_of(&goal).is_some()
                || goal.menu_since.is_some()
                || !asked.is_empty();
            let works = is_led(view, &goal) || goal.counts.working > 0;
            if !needs && !works {
                continue;
            }
            let title = view
                .places_of_goal(&goal.project, &goal.folder)
                .line(&goal.title, TEXT_BYTES);
            let is_told = (!asked.is_empty()).then(|| asked.contains(&true));
            found.push(Found {
                key: ItemKey::Goal(goal.id.clone()),
                needs,
                is_told,
                title: Titled::Plain(title),
                source: Source::Goal(Box::new(goal), tasks),
            });
        }
    }
    found
}

/// The summary's inputs from the first items, and the conversations among them to read.
pub(crate) fn prepare(
    ranked: Vec<Ranked>,
    sources: &Sources<'_>,
    stretch: &Stretch,
    name: &str,
) -> (LiveInputs, Vec<Option<ChatRef>>) {
    let others = ranked.len().saturating_sub(cm_remote::live::MAX_LIVE_ITEMS);
    let mut items = Vec::new();
    let mut reads = Vec::new();
    for Ranked {
        found, since, top, ..
    } in ranked.into_iter().take(cm_remote::live::MAX_LIVE_ITEMS)
    {
        let (item, read) = match found.source {
            Source::Chat(entry) => chat_item(&entry, found.title, top, since, sources),
            Source::Goal(goal, tasks) => (
                goal_item(&goal, &tasks, found.title, top, since, sources),
                None,
            ),
        };
        items.push(item);
        reads.push(read);
    }
    let phase = if items.is_empty() {
        LivePhase::Done
    } else {
        LivePhase::Run
    };
    let inputs = LiveInputs {
        items,
        others: u16::try_from(others).unwrap_or(u16::MAX),
        ..LiveInputs::quiet(phase, name, stretch)
    };
    (inputs, reads)
}

fn chat_item(
    entry: &ChatListEntry,
    title: Titled,
    top: Option<Top>,
    since: u64,
    sources: &Sources<'_>,
) -> (LiveInput, Option<ChatRef>) {
    let chat = &entry.chat;
    let account = chat.instance.as_uuid().hyphenated().to_string();
    let conversation = uuid::Uuid::parse_str(&chat.session)
        .ok()
        .map(|id| id.hyphenated().to_string());
    let need = top.map(|top| NeedInput {
        about: about_need(CONVERSATION),
        kind: need_kind(entry),
        crew: None,
        tag: sources.tag(&top.asker),
        chat: conversation
            .clone()
            .map(|conversation| (account.clone(), conversation)),
        card: None,
        command: None,
        top,
    });
    let item = LiveInput {
        kind: LiveItemKind::Chat,
        provider: entry.provider,
        is_you: need.is_some(),
        since,
        title,
        account: sources.machine.account_name(chat.instance),
        counts: None,
        step: (entry.state == ConversationState::Replying).then(|| LiveStep {
            k: LiveStepKind::Reply,
            ..LiveStep::default()
        }),
        route: conversation.map(|conversation| format!("c/{account}/{conversation}")),
        need,
    };
    (item, Some(chat.clone()))
}

fn need_kind(entry: &ChatListEntry) -> LiveNeedKind {
    if matches!(entry.need, Some(ChatNeed::Terminal { .. })) {
        return LiveNeedKind::Terminal;
    }
    match entry.state {
        ConversationState::NeedsAnswer => LiveNeedKind::Question,
        ConversationState::NeedsPlanReview => LiveNeedKind::Plan,
        _ => LiveNeedKind::Approval,
    }
}

fn goal_item(
    goal: &CrewGoal,
    tasks: &[CrewTask],
    title: Titled,
    top: Option<Top>,
    since: u64,
    sources: &Sources<'_>,
) -> LiveInput {
    let counts = &goal.counts;
    let step = sources.crew.and_then(|view| {
        let working = view.crew.working_of(&goal.id);
        if let Some(task) = working.first()
            && let Some(activity) = &task.activity
        {
            let places = view.places_of(task);
            return Some(LiveStep {
                k: step_kind(activity.kind),
                t: activity
                    .text
                    .as_deref()
                    .map(|text| places.line(text, TEXT_BYTES)),
                m: Some(task.member_name.clone()),
            });
        }
        is_led(view, goal).then(|| LiveStep {
            k: LiveStepKind::Lead,
            ..LiveStep::default()
        })
    });
    let need = top.map(|top| {
        let task = match &top.asker {
            Asker::Crew(Subject::Task(id)) => tasks.iter().find(|task| task.id == *id),
            _ => None,
        };
        let command = task
            .filter(|_| sources.audience == Audience::Quick)
            .and_then(command_input);
        let need = match &top.asker {
            Asker::Crew(Subject::Task(_)) if command.is_some() => Some(PushCrewNeed::Command),
            Asker::Crew(Subject::Task(_)) => task.and_then(task_need),
            Asker::Crew(Subject::Decision(_)) => Some(decision_need(decision_of(goal))),
            Asker::Crew(Subject::Thread(_)) => Some(PushCrewNeed::Thread),
            _ => need_of(goal).map(goal_need),
        };
        let about = match (&top.asker, task) {
            (_, Some(task)) => about_task(task),
            (Asker::Crew(Subject::Decision(_)), _) => about_need(DECISION),
            (Asker::Crew(Subject::Thread(_)), _) => about_need(THREAD),
            _ => about_code(need),
        };
        NeedInput {
            about,
            kind: LiveNeedKind::Crew,
            crew: need.map(PushCrewNeed::code),
            tag: sources.tag(&top.asker),
            chat: None,
            card: None,
            command,
            top,
        }
    });
    LiveInput {
        kind: LiveItemKind::Goal,
        provider: Provider::default(),
        is_you: need.is_some(),
        since,
        title,
        account: None,
        counts: Some([
            counts.needs_you,
            counts.working,
            counts.waiting,
            counts.for_lead,
            counts.closed,
        ]),
        step,
        route: Some(format!("g/{}/{}", goal.project, goal.id)),
        need,
    }
}

fn command_input(task: &CrewTask) -> Option<CommandInput> {
    let asked = CommandAsked::of(task)?;
    let provider = task.worker.provider().map(cm_proto::provider::wire);
    Some(CommandInput {
        task: task.id.clone(),
        is_decided_away: asked.is_read_whole(),
        question: asked.question,
        provider: provider.unwrap_or_default(),
    })
}

/// 駕駛員 starts, or is in a turn. A goal whose 駕駛員 merely keeps its conversation open is
/// `Running` for up to half an hour after its last turn: that is no work.
fn is_led(view: &View, goal: &CrewGoal) -> bool {
    match goal.state {
        CrewGoalState::Starting => true,
        CrewGoalState::Running => view.crew.is_leading(&goal.id),
        CrewGoalState::Idle | CrewGoalState::Waiting => false,
    }
}

fn step_kind(kind: CrewActivityKind) -> LiveStepKind {
    match kind {
        CrewActivityKind::Starting => LiveStepKind::Starting,
        CrewActivityKind::Thinking => LiveStepKind::Thinking,
        CrewActivityKind::Command => LiveStepKind::Command,
        CrewActivityKind::Tool => LiveStepKind::Tool,
        CrewActivityKind::Retrying => LiveStepKind::Retrying,
    }
}

/// What the read conversations say: when their turn began, their last line, and the card an
/// answer would name.
pub(crate) fn complete(inputs: &mut LiveInputs, states: &[Option<ChatState>]) {
    for (item, state) in inputs.items.iter_mut().zip(states) {
        let Some(state) = state else {
            continue;
        };
        if let Some(started) = state.status.turn_started_at
            && let Ok(started) = u64::try_from(started.as_second())
        {
            item.since = started;
        }
        if let Some(step) = &mut item.step {
            step.t = state.last_line.clone();
        }
        let Some(need) = &mut item.need else {
            continue;
        };
        if let Some(waiting) = state.first_card() {
            need.about = about_question(&waiting.id);
        }
        if !matches!(
            need.kind,
            LiveNeedKind::Approval | LiveNeedKind::Question | LiveNeedKind::Plan
        ) {
            continue;
        }
        need.card = state.first_card().map(|waiting| CardInput {
            id: waiting.id.clone(),
            mode: gate::mode_now(Some(state)),
            is_plain: allow::is_plain(&waiting.card, state.provider, &state.folder),
        });
    }
}
