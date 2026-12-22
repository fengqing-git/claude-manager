//! What the notice window's page may ask of the daemon: the pictures on its cards, to put a card
//! away, and the one answer that each card in the list is for. The daemon judges the answers as
//! it does those of the app's own pages; this keeps a page that was talked into something else
//! from asking for it, and a yes to what the card does not offer from being given here.

use cm_proto::chat::{CardAnswer, ChatAction, PermissionDecision, PlanDecision};
use cm_proto::method::Call;
use cm_proto::{ApiError, CrewPostKind, DeskNotice, DeskNoticeAnswer, DeskNoticeBody};

/// What the window is like as the page asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Now {
    /// Someone else operates this computer, who could press a button in this window.
    pub(super) is_operated: bool,
    /// The cards have been where they are for long enough to be read.
    pub(super) is_settled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Refusal {
    /// No card in the list is answered this way, or not any more.
    NoticeGone,
    /// A yes that the card does not offer: it is given in the app.
    OpenTheApp,
    Operated,
    TooSoon,
}

impl Refusal {
    fn reason(self) -> &'static str {
        match self {
            Self::NoticeGone => "notice_gone",
            Self::OpenTheApp => "open_the_app",
            Self::Operated => "operated",
            Self::TooSoon => "too_soon",
        }
    }
}

impl From<Refusal> for ApiError {
    fn from(refusal: Refusal) -> Self {
        let message = match refusal {
            Refusal::NoticeGone => "no notice here is answered with that",
            Refusal::OpenTheApp => "that is decided in the app",
            Refusal::Operated => "someone else operates this computer",
            Refusal::TooSoon => "the cards have only just come here",
        };
        Self::invalid_request(message).with_param("reason", refusal.reason())
    }
}

/// What an answer lets happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Yes {
    /// Nothing: a no, a choice, or words.
    No,
    /// This one thing, as the card shows it.
    Once,
    /// More than the card says.
    More,
}

pub(super) fn check(call: &Call, notices: &[DeskNotice], now: Now) -> Result<(), Refusal> {
    if matches!(
        call,
        Call::InstanceAvatarGet(_)
            | Call::PluginIcon(_)
            | Call::CrewMemberImage(_)
            | Call::DeskNoticeDismiss(_)
    ) {
        return Ok(());
    }
    let answered = notices.iter().find(|notice| {
        let answer = notice.answer.as_ref();
        answer.is_some_and(|answer| is_answer(call, answer))
    });
    let notice = answered.ok_or(Refusal::NoticeGone)?;
    match yes(call, &notice.body) {
        Yes::No => Ok(()),
        Yes::Once if !notice.can_allow => Err(Refusal::OpenTheApp),
        Yes::More => Err(Refusal::OpenTheApp),
        Yes::Once if now.is_operated => Err(Refusal::Operated),
        Yes::Once if !now.is_settled => Err(Refusal::TooSoon),
        Yes::Once => Ok(()),
    }
}

/// Whether `call` answers what `answer` names, and nothing beside it.
fn is_answer(call: &Call, answer: &DeskNoticeAnswer) -> bool {
    match (answer, call) {
        (DeskNoticeAnswer::ChatCard { chat, card }, Call::ChatCommandSend(command)) => {
            let is_this_card = matches!(
                &command.action,
                ChatAction::Answer { card: answered, .. } if answered == card
            );
            command.chat == *chat && is_this_card
        }
        (DeskNoticeAnswer::Chat { chat }, Call::ChatCommandSend(command)) => {
            command.chat == *chat && matches!(command.action, ChatAction::Send { .. })
        }
        (DeskNoticeAnswer::CrewQuestion { task, question }, Call::CrewAnswer(given)) => {
            given.task == *task && given.question == *question
        }
        (DeskNoticeAnswer::CrewApproval { task, question }, Call::CrewApproveCommand(given)) => {
            given.task == *task && given.question == *question
        }
        (DeskNoticeAnswer::CrewAsk { goal, ask }, Call::CrewAnswerAsk(given)) => {
            given.goal == *goal && given.ask == *ask
        }
        (DeskNoticeAnswer::CrewAsk { goal, ask }, Call::CrewDismissAsk(given)) => {
            given.goal == *goal && given.ask == *ask
        }
        (DeskNoticeAnswer::CrewThread { goal, thread }, Call::CrewBoardPost(post)) => {
            let is_reply = post.kind == CrewPostKind::Answer
                && post.to.is_empty()
                && post.paths.is_empty()
                && !post.is_to_lead
                && !post.is_to_all;
            post.goal == *goal && post.thread.as_ref() == Some(thread) && is_reply
        }
        (DeskNoticeAnswer::CrewHandIn { task }, Call::CrewMergeTasks(given)) => {
            given.tasks == [task.as_str()]
        }
        (DeskNoticeAnswer::CrewMerge { goal }, Call::CrewLandGoal(given)) => given.goal == *goal,
        (DeskNoticeAnswer::CrewGoal { goal }, Call::CrewSendGoal(given)) => given.goal == *goal,
        _ => false,
    }
}

fn yes(call: &Call, body: &DeskNoticeBody) -> Yes {
    match call {
        Call::ChatCommandSend(command) => match &command.action {
            ChatAction::Answer { answer, .. } => yes_to_a_card(answer, body),
            _ => Yes::No,
        },
        Call::CrewApproveCommand(given) if !given.approve => Yes::No,
        Call::CrewApproveCommand(given) if given.always => Yes::More,
        Call::CrewApproveCommand(_) | Call::CrewMergeTasks(_) | Call::CrewLandGoal(_) => Yes::Once,
        _ => Yes::No,
    }
}

fn yes_to_a_card(answer: &CardAnswer, body: &DeskNoticeBody) -> Yes {
    match answer {
        CardAnswer::Permission {
            decision, option, ..
        } => match decision {
            PermissionDecision::Deny => Yes::No,
            PermissionDecision::Allow if option.is_none() => Yes::Once,
            _ => Yes::More,
        },
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { .. },
        }
        | CardAnswer::SubSession { is_started: false }
        | CardAnswer::Question { .. } => Yes::No,
        // In the mode the card names, not one that asks less.
        CardAnswer::Plan {
            decision: PlanDecision::Approve { then },
        } if matches!(body, DeskNoticeBody::Plan { then: named, .. } if named == then) => Yes::Once,
        CardAnswer::SubSession { is_started: true } => Yes::Once,
        CardAnswer::Plan { .. } | CardAnswer::Terminal | CardAnswer::Unknown => Yes::More,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::notice_window::list::tests::notice;

    const ACCOUNT: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
    const OTHER: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e11";
    const READY: Now = Now {
        is_operated: false,
        is_settled: true,
    };

    fn chat(session: &str) -> Value {
        json!({"instance": ACCOUNT, "session": session})
    }

    fn card(answer: &Value, body: Value, can_allow: bool) -> DeskNotice {
        notice(
            "one",
            json!({"answer": answer, "body": body, "canAllow": can_allow}),
        )
    }

    fn approval(can_allow: bool) -> DeskNotice {
        card(
            &json!({"kind": "chatCard", "chat": chat("s-1"), "card": "c-1"}),
            json!({"kind": "approval", "tool": "Bash", "text": "ls"}),
            can_allow,
        )
    }

    fn ask(method: &str, params: Value, notices: &[DeskNotice], now: Now) -> Result<(), Refusal> {
        check(&Call::decode(method, params).unwrap(), notices, now)
    }

    fn answer_card(session: &str, card: &str, answer: Value) -> Value {
        json!({
            "chat": chat(session),
            "key": "k1",
            "action": {"kind": "answer", "card": card, "answer": answer},
        })
    }

    fn permission(decision: &str) -> Value {
        json!({"kind": "permission", "decision": decision})
    }

    #[test]
    fn pictures_and_putting_a_card_away_need_no_card() {
        for (method, params) in [
            ("instance.avatar", json!({"instance": ACCOUNT})),
            ("plugin.icon", json!({"plugin": ACCOUNT})),
            ("crew.memberImage", json!({"project": "p1", "member": "m1"})),
            ("deskNotice.dismiss", json!({"ids": ["one"]})),
        ] {
            assert_eq!(ask(method, params, &[], READY), Ok(()), "{method}");
        }
    }

    #[test]
    fn nothing_else_of_the_daemon_is_in_reach() {
        let all = [approval(true)];
        for (method, params) in [
            ("system.snapshot", Value::Null),
            ("system.shutdown", json!({"force": true})),
            ("instance.list", Value::Null),
            ("deskNotice.list", Value::Null),
            ("deskNotice.setQuiet", json!({"until": "hour"})),
            ("crew.landGoal", json!({"goal": "g1"})),
            ("crew.mergeTasks", json!({"tasks": ["t1"]})),
        ] {
            assert_eq!(
                ask(method, params, &all, READY),
                Err(Refusal::NoticeGone),
                "{method}"
            );
        }
    }

    #[test]
    fn a_card_is_answered_as_long_as_it_is_in_the_list() {
        let allow = || answer_card("s-1", "c-1", permission("allow"));
        let given =
            |params: Value, notices: &[DeskNotice]| ask("chat.command", params, notices, READY);
        assert_eq!(given(allow(), &[approval(true)]), Ok(()));
        assert_eq!(given(allow(), &[]), Err(Refusal::NoticeGone));
        for (session, card) in [("s-2", "c-1"), ("s-1", "c-2")] {
            let other = answer_card(session, card, permission("allow"));
            assert_eq!(given(other, &[approval(true)]), Err(Refusal::NoticeGone));
        }
        let mut elsewhere = allow();
        elsewhere["chat"]["instance"] = json!(OTHER);
        assert_eq!(
            given(elsewhere, &[approval(true)]),
            Err(Refusal::NoticeGone)
        );
        // Nothing but the answer to it: no words into the conversation, no other mode.
        for action in [
            json!({"kind": "send", "text": "go on"}),
            json!({"kind": "stop"}),
            json!({"kind": "setMode", "mode": "bypass", "confirmDangerous": true}),
        ] {
            let command = json!({"chat": chat("s-1"), "key": "k1", "action": action});
            assert_eq!(given(command, &[approval(true)]), Err(Refusal::NoticeGone));
        }
    }

    #[test]
    fn a_yes_takes_a_card_that_offers_it() {
        let given = |answer: Value, can_allow: bool| {
            let params = answer_card("s-1", "c-1", answer);
            ask("chat.command", params, &[approval(can_allow)], READY)
        };
        assert_eq!(
            given(permission("allow"), false),
            Err(Refusal::OpenTheApp),
            "not all of it shows"
        );
        assert_eq!(given(permission("deny"), false), Ok(()));
        // More than this once is given in the app.
        let mut standing = permission("allow");
        standing["option"] = json!(1);
        for more in [
            standing,
            permission("allowSession"),
            json!({"kind": "terminal"}),
        ] {
            assert_eq!(
                given(more.clone(), true),
                Err(Refusal::OpenTheApp),
                "{more}"
            );
        }
    }

    #[test]
    fn nobody_else_says_yes_here_and_nobody_by_accident() {
        let given = |decision: &str, now: Now| {
            let params = answer_card("s-1", "c-1", permission(decision));
            ask("chat.command", params, &[approval(true)], now)
        };
        let operated = Now {
            is_operated: true,
            ..READY
        };
        let moving = Now {
            is_settled: false,
            ..READY
        };
        assert_eq!(given("allow", operated), Err(Refusal::Operated));
        assert_eq!(given("allow", moving), Err(Refusal::TooSoon));
        assert_eq!(given("deny", operated), Ok(()));
        assert_eq!(given("deny", moving), Ok(()));
    }

    #[test]
    fn a_plan_goes_ahead_only_in_the_mode_its_card_names() {
        let answer = json!({"kind": "chatCard", "chat": chat("s-1"), "card": "c-1"});
        let plan = |can_allow: bool| {
            let body = json!({"kind": "plan", "text": "1. Do it", "then": "default"});
            card(&answer, body, can_allow)
        };
        let given = |decision: Value, notice: DeskNotice| {
            let params = answer_card("s-1", "c-1", json!({"kind": "plan", "decision": decision}));
            ask("chat.command", params, &[notice], READY)
        };
        let approve = |then: &str| json!({"kind": "approve", "then": then});
        assert_eq!(given(approve("default"), plan(true)), Ok(()));
        assert_eq!(
            given(approve("default"), plan(false)),
            Err(Refusal::OpenTheApp)
        );
        for mode in ["acceptEdits", "auto", "bypass"] {
            assert_eq!(
                given(approve(mode), plan(true)),
                Err(Refusal::OpenTheApp),
                "{mode}"
            );
        }
        let keep = json!({"kind": "keepPlanning", "note": "Smaller"});
        assert_eq!(given(keep, plan(false)), Ok(()));
    }

    #[test]
    fn questions_and_replies_are_no_yes() {
        let operated = Now {
            is_operated: true,
            is_settled: false,
        };
        let question = card(
            &json!({"kind": "chatCard", "chat": chat("s-1"), "card": "c-1"}),
            json!({"kind": "question", "questions": []}),
            false,
        );
        let answered = answer_card(
            "s-1",
            "c-1",
            json!({"kind": "question", "answers": [], "isSkipped": true}),
        );
        assert_eq!(ask("chat.command", answered, &[question], operated), Ok(()));
        let finished = card(
            &json!({"kind": "chat", "chat": chat("s-1")}),
            json!({"kind": "chatFinished"}),
            false,
        );
        let send = |session: &str| {
            json!({
                "chat": chat(session),
                "key": "k1",
                "action": {"kind": "send", "text": "go on"},
            })
        };
        let finished = [finished];
        let given = |params: Value| ask("chat.command", params, &finished, operated);
        assert_eq!(given(send("s-1")), Ok(()));
        assert_eq!(given(send("s-2")), Err(Refusal::NoticeGone));
        let answered = answer_card("s-1", "c-1", permission("deny"));
        assert_eq!(given(answered), Err(Refusal::NoticeGone));
    }

    /// Every answer of 協作: what it is for, what gives it, the same for something else, and
    /// whether it is a yes.
    #[test]
    fn the_crews_cards_take_their_own_answers_alone() {
        let hidden = || json!({"kind": "hidden"});
        for (answer, method, given, astray, is_yes) in [
            (
                json!({"kind": "crewQuestion", "task": "t1", "question": "q1"}),
                "crew.answer",
                json!({"task": "t1", "question": "q1", "answer": "A"}),
                json!({"task": "t1", "question": "q2", "answer": "A"}),
                false,
            ),
            (
                json!({"kind": "crewApproval", "task": "t1", "question": "q1"}),
                "crew.approve",
                json!({"task": "t1", "question": "q1", "approve": true}),
                json!({"task": "t2", "question": "q1", "approve": true}),
                true,
            ),
            (
                json!({"kind": "crewApproval", "task": "t1", "question": "q1"}),
                "crew.approve",
                json!({"task": "t1", "question": "q1", "approve": false, "note": "No"}),
                json!({"task": "t1", "question": "q2", "approve": false}),
                false,
            ),
            (
                json!({"kind": "crewAsk", "goal": "g1", "ask": "a1"}),
                "crew.answerAsk",
                json!({"goal": "g1", "ask": "a1", "answer": "A"}),
                json!({"goal": "g2", "ask": "a1", "answer": "A"}),
                false,
            ),
            (
                json!({"kind": "crewAsk", "goal": "g1", "ask": "a1"}),
                "crew.dismissAsk",
                json!({"goal": "g1", "ask": "a1"}),
                json!({"goal": "g1", "ask": "a2"}),
                false,
            ),
            (
                json!({"kind": "crewThread", "goal": "g1", "thread": "h1"}),
                "crew.boardPost",
                json!({"goal": "g1", "thread": "h1", "kind": "answer", "text": "A"}),
                json!({"goal": "g1", "kind": "answer", "text": "A"}),
                false,
            ),
            (
                json!({"kind": "crewHandIn", "task": "t1"}),
                "crew.mergeTasks",
                json!({"tasks": ["t1"]}),
                json!({"tasks": ["t1", "t2"]}),
                true,
            ),
            (
                json!({"kind": "crewMerge", "goal": "g1"}),
                "crew.landGoal",
                json!({"goal": "g1"}),
                json!({"goal": "g2"}),
                true,
            ),
            (
                json!({"kind": "crewGoal", "goal": "g1"}),
                "crew.sendGoal",
                json!({"goal": "g1", "key": "k1", "text": "Go on"}),
                json!({"goal": "g2", "key": "k1", "text": "Go on"}),
                false,
            ),
        ] {
            let offers = [card(&answer, hidden(), true)];
            assert_eq!(
                ask(method, given.clone(), &offers, READY),
                Ok(()),
                "{answer}"
            );
            let gone = Err(Refusal::NoticeGone);
            assert_eq!(ask(method, astray, &offers, READY), gone, "{answer}");
            let without = [card(&answer, hidden(), false)];
            let expected = if is_yes {
                Err(Refusal::OpenTheApp)
            } else {
                Ok(())
            };
            assert_eq!(ask(method, given, &without, READY), expected, "{answer}");
        }
    }

    #[test]
    fn a_reply_on_the_board_is_no_decision_and_goes_to_nobody_else() {
        let answer = json!({"kind": "crewThread", "goal": "g1", "thread": "h1"});
        let offers = [card(&answer, json!({"kind": "hidden"}), true)];
        for (field, value) in [
            ("kind", json!("decision")),
            ("kind", json!("question")),
            ("isToAll", json!(true)),
            ("isToLead", json!(true)),
            ("to", json!(["t9"])),
            ("paths", json!(["src"])),
        ] {
            let mut post = json!({"goal": "g1", "thread": "h1", "kind": "answer", "text": "A"});
            post[field] = value;
            assert_eq!(
                ask("crew.boardPost", post, &offers, READY),
                Err(Refusal::NoticeGone),
                "{field}"
            );
        }
    }

    #[test]
    fn a_command_approved_for_good_is_approved_in_the_app() {
        let answer = json!({"kind": "crewApproval", "task": "t1", "question": "q1"});
        let offers = [card(&answer, json!({"kind": "hidden"}), true)];
        let always = json!({"task": "t1", "question": "q1", "approve": true, "always": true});
        assert_eq!(
            ask("crew.approve", always, &offers, READY),
            Err(Refusal::OpenTheApp)
        );
    }

    #[test]
    fn the_page_reads_the_reason() {
        for (refusal, reason) in [
            (Refusal::NoticeGone, "notice_gone"),
            (Refusal::OpenTheApp, "open_the_app"),
            (Refusal::Operated, "operated"),
            (Refusal::TooSoon, "too_soon"),
        ] {
            assert_eq!(ApiError::from(refusal).param("reason"), Some(reason));
        }
    }
}
