//! One phone's summary: what works here as the inputs say, worded
//! for its language, with the detail only a phone that shows detail gets, and a need that says
//! and offers only what its notification to that phone did. A member's command is there whole,
//! with 允許 and 拒絕, or not at all: then the need only says whether the app or the computer
//! decides it.

use std::collections::HashMap;

use cm_remote::api::{KnownProviders, Method, PhoneCapabilities, PhoneCapability, SeenDigest};
use cm_remote::live::{
    LIVE_ACT_ALLOW, LIVE_ACT_DENY, LIVE_VERSION, LiveAnswer, LiveItem, LiveItemState, LiveNeed,
    LiveNeedKind, LiveStep, LiveSummary, MAX_LIVE_ITEMS, MAX_LIVE_QUESTION_LEN,
};
use cm_remote::{PushMessage, PushMessageDetail, PushMessageKind};

use super::inputs::{CommandInput, LiveInput, LiveInputs, NeedInput};
use crate::remote::list::words::Language;
use crate::remote::push::allow;

/// What one phone is told, and how.
pub(crate) struct PhoneView {
    pub(crate) language: Language,
    pub(crate) is_detailed: bool,
    /// Whose agents its app can name, and so which accounts it hears of.
    pub(crate) known: KnownProviders,
    pub(crate) capabilities: PhoneCapabilities,
    /// The notifications it was sent of what needs the person, by collapse tag.
    pub(crate) cards: HashMap<String, PushMessage>,
}

/// The summary for `view`'s phone, fitted; its time is set as it is sealed.
pub(crate) fn summarize(inputs: &LiveInputs, view: &PhoneView) -> LiveSummary {
    let inputs = inputs.told_to(view.known);
    let detailed = view.is_detailed;
    let mut summary = LiveSummary {
        v: LIVE_VERSION,
        t: 0,
        n: inputs.name.clone(),
        p: inputs.phase,
        i: Vec::new(),
        o: inputs.others,
        d: inputs.done,
        f: inputs
            .finished
            .as_ref()
            .filter(|_| detailed)
            .and_then(|title| title.get(view.language))
            .map(str::to_owned),
        y: None,
    };
    for (index, item) in inputs.items.iter().take(MAX_LIVE_ITEMS).enumerate() {
        summary.i.push(LiveItem {
            k: item.kind,
            pv: view.known.told(item.provider),
            s: if item.is_you {
                LiveItemState::You
            } else {
                LiveItemState::Work
            },
            h: item
                .title
                .get(view.language)
                .filter(|_| detailed)
                .map(str::to_owned),
            w: item.account.clone().filter(|_| detailed),
            a: item.since,
            g: item.counts,
            x: item.step.as_ref().map(|step| LiveStep {
                k: step.k,
                t: step.t.clone().filter(|_| detailed),
                m: step.m.clone().filter(|_| detailed),
            }),
            r: item.route.clone().filter(|_| index == 0 || item.is_you),
        });
    }
    summary.y = inputs
        .items
        .iter()
        .take(MAX_LIVE_ITEMS)
        .enumerate()
        .find(|(_, item)| item.is_you)
        .and_then(|(index, item)| need(index, item, view));
    summary.fit();
    summary
}

fn need(index: usize, item: &LiveInput, view: &PhoneView) -> Option<LiveNeed> {
    let need = item.need.as_ref()?;
    let mut said = LiveNeed {
        i: u8::try_from(index).ok()?,
        k: need.kind,
        pv: view.known.told(item.provider),
        c: need.crew,
        ..LiveNeed::default()
    };
    let message = notified(need, view);
    if let Some(command) = &need.command {
        say_command(&mut said, need, command, message, view);
        return Some(said);
    }
    let Some(message) = message else {
        return Some(said);
    };
    let detailed = view.is_detailed;
    let words = match &message.detail {
        Some(PushMessageDetail::Command { command, .. }) => Some(command),
        Some(PushMessageDetail::Question { first, .. }) => Some(first),
        Some(PushMessageDetail::Line { text }) if need.kind == LiveNeedKind::Crew => Some(text),
        _ => None,
    };
    if let Some(words) = words.filter(|words| detailed && !words.text.is_empty()) {
        said.q = Some(words.text.clone());
        said.qc = words.is_cut || words.text.len() > MAX_LIVE_QUESTION_LEN;
    }
    if let Some(PushMessageDetail::Question { count, .. }) = &message.detail {
        said.qn = Some(*count);
    }
    if let Some(PushMessageDetail::Command { tool, .. }) = &message.detail {
        said.tl = Some(tool.text.clone()).filter(|tool| detailed && !tool.is_empty());
    }
    said.w = member_of(message).filter(|_| detailed);
    if need.kind == LiveNeedKind::Approval {
        offer(&mut said, need, message, view);
    }
    Some(said)
}

/// The member the notification names.
fn member_of(message: &PushMessage) -> Option<String> {
    let member = message.crew.as_ref()?.member.as_ref()?;
    Some(member.text.clone()).filter(|member| !member.is_empty())
}

/// The command a member asks to run, as `message`, its notification, had it: the whole of it
/// where 允許 stands beside it. Else 拒絕 alone tells the phone that the app has it, and neither
/// that only the computer decides.
fn say_command(
    said: &mut LiveNeed,
    need: &NeedInput,
    command: &CommandInput,
    message: Option<&PushMessage>,
    view: &PhoneView,
) {
    said.pv = view.known.told(command.provider);
    said.t = Some(command.task.clone());
    if let Some(message) = message.filter(|_| view.is_detailed) {
        said.w = member_of(message);
        said.h = Some(message.title.text.clone()).filter(|title| !title.is_empty());
    }
    let needed = Method::ApproveCrewCommand.capabilities();
    if !command.is_decided_away || view.capabilities.missing(needed).is_some() {
        return;
    }
    said.act = LIVE_ACT_DENY;
    said.ans = need.tag.clone().map(|tag| LiveAnswer {
        q: Some(command.question.clone()),
        ct: tag,
        ..LiveAnswer::default()
    });
    let whole = match message.and_then(|message| message.detail.as_ref()) {
        Some(PushMessageDetail::Command { command, .. }) => Some(&command.text),
        _ => None,
    };
    let is_allowed =
        message.is_some_and(|message| message.actions_to_offer(view.is_detailed).allow);
    if let Some(whole) = whole.filter(|_| is_allowed) {
        said.act |= LIVE_ACT_ALLOW;
        said.q = Some(whole.clone());
    }
}

/// The notification `view`'s phone was sent about `need`, while it still is about it.
fn notified<'a>(need: &NeedInput, view: &'a PhoneView) -> Option<&'a PushMessage> {
    let message = view.cards.get(need.tag.as_ref()?)?;
    let is_about_it = match need.kind {
        LiveNeedKind::Approval | LiveNeedKind::Question | LiveNeedKind::Plan => need
            .card
            .as_ref()
            .is_some_and(|card| message.card.as_deref() == Some(card.id.as_str())),
        LiveNeedKind::Terminal => message.kind == PushMessageKind::NeedsYou,
        LiveNeedKind::Crew => {
            let asked = message
                .crew
                .as_ref()
                .and_then(|crew| crew.question.as_ref());
            message.kind.is_crew() && asked == need.command.as_ref().map(|asked| &asked.question)
        }
    };
    is_about_it.then_some(message)
}

/// The notification's 允許 and 拒絕: 允許 only beside the whole command, where nothing else is
/// asked with it, on a phone that shows it, and where the conversation's mode lets this phone
/// allow.
fn offer(said: &mut LiveNeed, need: &NeedInput, message: &PushMessage, view: &PhoneView) {
    let (Some(card), Some((account, conversation)), Some(tag)) =
        (&need.card, &need.chat, &need.tag)
    else {
        return;
    };
    if !view.capabilities.contains(PhoneCapability::Answer) {
        return;
    }
    let offered = message.actions_to_offer(view.is_detailed);
    let may_allow = offered.allow
        && card.is_plain
        && !said.qc
        && said.q.is_some()
        && allow::allows_in_mode(&card.id, card.mode, &view.capabilities);
    let bit = |on: bool, bit: u8| if on { bit } else { 0 };
    said.act = bit(may_allow, LIVE_ACT_ALLOW) | bit(offered.deny, LIVE_ACT_DENY);
    if said.act == 0 {
        return;
    }
    said.ans = Some(LiveAnswer {
        a: account.clone(),
        c: conversation.clone(),
        k: card.id.clone(),
        ct: tag.clone(),
        s: may_allow.then(|| SeenDigest::of(message).to_hex()),
        ..LiveAnswer::default()
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cm_chat_proto::Provider;
    use cm_remote::api::{NotificationKind, NotificationPrefs};
    use cm_remote::live::{LiveItemKind, LivePhase, LiveStepKind};
    use cm_remote::{ComputerId, PushTarget, PushTrigger};

    use super::*;
    use crate::remote::live::inputs::{Asker, CardInput, Top};
    use crate::remote::live::stretch::Titled;
    use crate::remote::push::crew::Subject;

    const BOTH: u8 = LIVE_ACT_ALLOW | LIVE_ACT_DENY;

    fn goal(is_you: bool) -> LiveInput {
        LiveInput {
            kind: LiveItemKind::Goal,
            provider: Provider::default(),
            is_you,
            since: 1_765_399_000,
            title: Titled::Plain("整理推播設定".to_owned()),
            account: None,
            counts: Some([0, 2, 1, 0, 3]),
            step: Some(LiveStep {
                k: LiveStepKind::Command,
                t: Some("cargo test".to_owned()),
                m: Some("後端".to_owned()),
            }),
            route: Some("g/p1/g1".to_owned()),
            need: is_you.then(|| NeedInput {
                top: Top {
                    asker: Asker::Crew(Subject::Task("t1".to_owned())),
                    since: None,
                },
                about: "question:q1".to_owned(),
                kind: LiveNeedKind::Crew,
                crew: Some(1),
                tag: Some("tag".to_owned()),
                chat: None,
                card: None,
                command: None,
            }),
        }
    }

    fn view(is_detailed: bool) -> PhoneView {
        PhoneView {
            language: Language::Traditional,
            is_detailed,
            known: KnownProviders::default(),
            capabilities: PhoneCapabilities::default(),
            cards: HashMap::new(),
        }
    }

    fn inputs() -> LiveInputs {
        LiveInputs {
            phase: LivePhase::Run,
            name: "MacBook Pro".to_owned(),
            items: vec![goal(true), goal(false), goal(false), goal(false)],
            others: 2,
            done: 4,
            finished: Some(Titled::ByLanguage(vec![
                (Language::English, "Fix login".to_owned()),
                (Language::Traditional, "修好登入".to_owned()),
            ])),
            less: BTreeMap::new(),
        }
    }

    #[test]
    fn a_phone_that_does_not_hear_of_every_account_is_told_what_is_left() {
        let mut inputs = inputs();
        let [claude, codex] = KnownProviders::FEWER;
        let done = LiveInputs {
            phase: LivePhase::Done,
            name: inputs.name.clone(),
            ..LiveInputs::default()
        };
        let one = LiveInputs {
            phase: LivePhase::Run,
            items: vec![goal(false)],
            ..done.clone()
        };
        let told = |inputs: &LiveInputs, known| {
            let view = PhoneView {
                known,
                ..view(true)
            };
            let summary = summarize(inputs, &view);
            (summary.p, summary.i.len(), summary.o, summary.d)
        };
        let everything = (LivePhase::Run, 3, 2, 4);
        inputs.less.insert(claude, done);
        assert_eq!(told(&inputs, claude), (LivePhase::Done, 0, 0, 0));
        assert_eq!(told(&inputs, codex), everything, "it hears of each account");
        inputs.less.insert(codex, one);
        assert_eq!(told(&inputs, claude), (LivePhase::Done, 0, 0, 0));
        assert_eq!(told(&inputs, codex), (LivePhase::Run, 1, 0, 0));
        assert_eq!(told(&inputs, KnownProviders::ALL), everything);
    }

    #[test]
    fn a_phone_that_shows_detail_reads_the_words_in_its_language() {
        let summary = summarize(&inputs(), &view(true));
        assert_eq!(summary.i.len(), 3, "three at most");
        assert_eq!((summary.o, summary.d), (2, 4));
        assert_eq!(summary.f.as_deref(), Some("修好登入"));
        let first = &summary.i[0];
        assert_eq!(first.h.as_deref(), Some("整理推播設定"));
        assert_eq!(first.g, Some([0, 2, 1, 0, 3]));
        let step = first.x.as_ref().unwrap();
        assert_eq!(
            (step.t.as_deref(), step.m.as_deref()),
            (Some("cargo test"), Some("後端"))
        );
        let need = summary.y.unwrap();
        assert_eq!((need.i, need.k, need.c), (0, LiveNeedKind::Crew, Some(1)));
        assert_eq!(
            (need.w, need.q, need.act),
            (None, None, 0),
            "no notification went"
        );
    }

    #[test]
    fn what_is_codexs_is_said_to_be_to_a_phone_that_knows_codex() {
        let mut inputs = inputs();
        inputs.items[0].provider = Provider::Codex;
        let [claude, codex] = KnownProviders::FEWER;
        for (known, provider) in [(codex, Provider::Codex), (claude, Provider::Claude)] {
            for is_detailed in [true, false] {
                let view = PhoneView {
                    known,
                    ..view(is_detailed)
                };
                let summary = summarize(&inputs, &view);
                assert_eq!(summary.y.unwrap().pv, provider);
                let items: Vec<_> = summary.i.iter().map(|item| item.pv).collect();
                assert_eq!(items, [provider, Provider::Claude, Provider::Claude]);
            }
        }
    }

    #[test]
    fn a_phone_without_detail_reads_no_words() {
        let summary = summarize(&inputs(), &view(false));
        assert_eq!(summary.f, None);
        for item in &summary.i {
            assert_eq!(item.h, None);
            let step = item.x.as_ref().unwrap();
            assert_eq!(
                (step.k, step.t.as_ref(), step.m.as_ref()),
                (LiveStepKind::Command, None, None)
            );
            assert_eq!(item.g, Some([0, 2, 1, 0, 3]));
        }
    }

    #[test]
    fn only_the_first_item_and_what_needs_the_person_say_where_they_lead() {
        let mut inputs = inputs();
        inputs.items = vec![goal(false), goal(false), goal(true)];
        let summary = summarize(&inputs, &view(true));
        let routes: Vec<bool> = summary.i.iter().map(|item| item.r.is_some()).collect();
        assert_eq!(routes, [true, false, true]);
        assert_eq!(summary.y.unwrap().i, 2);
    }

    /// The notification of `trigger`, on a phone that may do everything.
    fn told(trigger: PushTrigger<'_>, conversation: Option<[u8; 16]>) -> PushMessage {
        let capabilities = PhoneCapabilities::all();
        let target = PushTarget {
            computer: ComputerId::from_bytes([3; 16]),
            account: [1; 16],
            conversation,
            provider: Provider::default(),
            title: "修正登入頁",
            collapse_tag: "tag",
            created_at_millis: 1,
            capabilities: &capabilities,
        };
        let prefs = NotificationPrefs {
            language: "zh-TW".to_owned(),
            is_detailed: true,
            kinds: vec![NotificationKind::NeedsYou],
        };
        let built = PushMessage::build(trigger, &target, &prefs, |_, _| "a".to_owned());
        built.unwrap().expect("the phone takes it")
    }

    /// What is said of `need` to that phone, whose last notification is `message`.
    fn said_after(message: &PushMessage, need: NeedInput) -> LiveNeed {
        let mut inputs = inputs();
        inputs.items[0].need = Some(need);
        let view = PhoneView {
            capabilities: PhoneCapabilities::all(),
            cards: HashMap::from([("tag".to_owned(), message.clone())]),
            ..view(true)
        };
        summarize(&inputs, &view).y.expect("a need")
    }

    /// The phone still has the notification of the question before: its command never stands
    /// beside the answers to this one.
    #[test]
    fn the_command_of_the_question_before_is_not_said_with_this_ones_answers() {
        let need = |question: &str| NeedInput {
            command: Some(CommandInput {
                task: "t1".to_owned(),
                question: question.to_owned(),
                provider: Provider::default(),
                is_decided_away: true,
            }),
            ..goal(true).need.expect("a need")
        };
        let asks = PushTrigger::CrewCommand {
            project: "p1",
            goal: "g1",
            task: "t1",
            member: "前端",
            question: "q1",
            command: "git fetch",
        };
        let message = told(asks, None);
        let answered = |need: &LiveNeed| need.ans.clone().and_then(|answer| answer.q);
        let own = said_after(&message, need("q1"));
        assert_eq!((own.q.as_deref(), own.act), (Some("git fetch"), BOTH));
        assert_eq!(answered(&own).as_deref(), Some("q1"));
        let next = said_after(&message, need("q2"));
        assert_eq!((next.q.as_deref(), next.act), (None, LIVE_ACT_DENY));
        assert_eq!(answered(&next).as_deref(), Some("q2"));
    }

    /// The same of a conversation's cards: nothing is said or offered of the one that waits now.
    #[test]
    fn the_command_of_the_card_before_is_not_said_with_this_ones_answers() {
        let need = |id: &str| NeedInput {
            kind: LiveNeedKind::Approval,
            crew: None,
            chat: Some(("a1".to_owned(), "c1".to_owned())),
            card: Some(CardInput {
                id: id.to_owned(),
                mode: cm_chat_proto::PermissionModeId::Default,
                is_plain: true,
            }),
            ..goal(true).need.expect("a need")
        };
        let card = crate::remote::tests::api::permission("request-1", "git fetch").card;
        let asks = PushTrigger::Card {
            id: "request-1",
            card: &card,
        };
        let message = told(asks, Some([2; 16]));
        let own = said_after(&message, need("request-1"));
        assert_eq!((own.q.as_deref(), own.act), (Some("git fetch"), BOTH));
        assert_eq!(own.ans.expect("an answer").k, "request-1");
        let next = said_after(&message, need("request-2"));
        assert_eq!((next.q, next.act, next.ans), (None, 0, None));
    }
}
