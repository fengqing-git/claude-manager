//! What needs the person rings on the phone's Live Activity first (remote.md, 有事要你時先由靈動島響):
//! a conversation's card, its notification without a sound after that and with one a minute
//! later; and whatever else the server says or does, the notification ringing at once, once.

mod again;
mod codex;
#[cfg(unix)]
mod crew;
#[cfg(unix)]
mod day;
mod ends;
mod held;
#[cfg(unix)]
mod next;

use std::collections::HashMap;

use cm_chat_proto::ChatNeed;
use tokio::time::Instant;

use super::*;
use crate::remote::live::send::Hurry;
use crate::remote::testing::server::Alerting;

/// Past the five seconds after which a need is told.
const TOLD: Duration = Duration::from_millis(5_100);
const LONG: Duration = Duration::from_secs(20 * 60);

/// A phone given `quickApprove`, told of everything with its detail by a server that is
/// `alerting`; work goes on, so that the server said by now what it knows.
async fn quick(alerting: Alerting) -> Api {
    let mut api = given(&["quickApprove"], alerting).await;
    api.replies("Reading the tests");
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.lives().len(), 1);
    api
}

/// The same with `features`, nothing at work.
async fn given(features: &[&str], alerting: Alerting) -> Api {
    let mut api = detailed().await;
    api.harness.server.set_alerting(alerting);
    let asked = json!({"chat": {"protocol": 1}, "features": features});
    let described = api.call("computer.get", asked).await.unwrap();
    assert_eq!(described["features"], json!(features), "{described}");
    api
}

impl Api {
    /// Every notification the phone got, opened as it opens them.
    fn told(&self) -> Vec<PushMessage> {
        let key = self.phone.push_key.clone().expect("paired");
        let pushes = self.harness.server.pushes();
        pushes
            .iter()
            .map(|push| {
                let mut ring = PushKeyRing::new(key.clone());
                ring.open_message(&push.payload).expect("it opens")
            })
            .collect()
    }

    /// Of each: whether it needs the person, and whether it makes a sound. The phone takes one
    /// that says it was made when the last one of its collapse id was for that one.
    fn rung(&self) -> Vec<(bool, bool)> {
        let mut last = HashMap::new();
        let told = self.told();
        let sounds = |message: &PushMessage| {
            let made = (message.created_at_millis, SeenDigest::of(message));
            let is_same = last.insert(message.collapse_id.clone(), made) == Some(made);
            let is_withdrawal = message.kind == PushMessageKind::Withdraw;
            (
                message.kind.needs_person(),
                !(is_same || message.is_quiet || is_withdrawal),
            )
        };
        told.iter().map(sounds).collect()
    }

    /// How each submission asked this phone's activity to be hurried.
    fn hurried(&self) -> Vec<Option<Hurry>> {
        let device = self.phone.device.to_string();
        let of = |submission: &LiveSubmission| {
            let mut phones = submission.phones.iter();
            phones.find(|phone| phone.device == device)?.hurry
        };
        self.lives().iter().map(of).collect()
    }

    fn alerts(&self) -> usize {
        let hurried = self.hurried();
        let alerts = hurried.iter().filter(|how| **how == Some(Hurry::Alert));
        alerts.count()
    }

    /// The conversation comes to wait on `card`'s approval of `command`.
    fn asks(&self, card: &str, command: &str) {
        self.asks_in(&chat(), card, command);
    }

    /// The same in another conversation of the account's.
    fn asks_in(&self, chat: &ChatRef, card: &str, command: &str) {
        let mut state = live(PermissionModeId::Default);
        state.status.state = ConversationState::NeedsApproval;
        state.cards = vec![permission(card, command)];
        self.chats.set(chat.clone(), state);
        let listed = ChatListEntry {
            chat: chat.clone(),
            need: Some(ChatNeed::Approval {
                tool: "Bash".to_owned(),
                subject: command.to_owned(),
            }),
            ..entry(ConversationState::NeedsApproval, false)
        };
        self.chats.tell(ChatChange::Listed(Box::new(listed)));
    }

    async fn passes(&mut self, seconds: u64) {
        self.idle(Duration::from_secs(seconds)).await;
    }

    /// Time passes until the activity rings for the first time.
    async fn rings_there(&mut self) {
        let by = Instant::now() + 2 * TOLD;
        while self.alerts() == 0 {
            assert!(Instant::now() < by, "nothing rang there");
            self.idle(Duration::from_millis(10)).await;
        }
    }
}

const QUIET: (bool, bool) = (true, false);
const ALOUD: (bool, bool) = (true, true);
const GONE: (bool, bool) = (false, false);

#[tokio::test(start_paused = true)]
async fn a_card_rings_on_the_live_activity_and_by_itself_a_minute_later() {
    let mut api = quick(Alerting::TAKEN).await;
    api.asks_to_run("pnpm test");
    let asked = Instant::now();
    api.idle(TOLD).await;
    assert_eq!(api.hurried(), [None, Some(Hurry::Alert)]);
    let submission = api.lives().pop().unwrap();
    assert!(submission.active && submission.urgent);
    let summary = api.summary(&submission);
    let need = summary.y.as_ref().expect("a need");
    assert_eq!((need.i, need.k), (0, LiveNeedKind::Approval));
    assert_eq!(need.q.as_deref(), Some("pnpm test"));
    assert_eq!(need.act, LIVE_ACT_ALLOW | LIVE_ACT_DENY);
    // Its notification is there for the answer to name before it goes.
    let told = api.told();
    assert_eq!(api.rung(), [QUIET]);
    let answer = need.ans.as_ref().unwrap();
    assert_eq!(answer.s, Some(SeenDigest::of(&told[0]).to_hex()));
    assert!(told[0].collapse_id.ends_with(&format!(".{}", answer.ct)));
    assert!(told[0].actions.allow && told[0].actions.deny);

    api.idle(Duration::from_secs(58)).await;
    assert_eq!(api.rung(), [QUIET], "not before a minute");
    api.idle(Duration::from_secs(3)).await;
    assert_eq!(api.rung(), [QUIET, ALOUD]);
    let told = api.told();
    assert_eq!(told[1].collapse_id, told[0].collapse_id, "the same one");
    assert_eq!(SeenDigest::of(&told[1]), SeenDigest::of(&told[0]));
    assert!(told[1].created_at_millis >= told[0].created_at_millis);
    let at = api.harness.server.pushed_at();
    assert_eq!((at[0] - asked).as_secs(), 5, "the server answers at once");
    assert_eq!((at[1] - at[0]).as_secs(), 60);

    api.idle(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD], "once, however long it waits");
    assert_eq!(api.alerts(), 1);
}

/// The table of what may go wrong: each time the notification makes its sound, once.
#[tokio::test(start_paused = true)]
async fn whatever_else_the_server_says_the_notification_rings_at_once() {
    let minute = Duration::from_secs(60);
    for refusal in [
        LiveRefusal::Invalid,
        LiveRefusal::RateLimited(minute),
        LiveRefusal::Off(minute),
        LiveRefusal::ComputerIdTaken,
        LiveRefusal::Unsupported,
        LiveRefusal::Other,
    ] {
        let mut api = quick(Alerting::TAKEN).await;
        api.asks_to_run("pnpm test");
        api.harness.server.refuse_next_live(refusal);
        api.idle(TOLD).await;
        assert_eq!(api.hurried(), [None, Some(Hurry::Alert)], "{refusal:?}");
        assert_eq!(api.rung(), [ALOUD], "{refusal:?}");
        api.idle(LONG).await;
        assert_eq!(api.rung(), [ALOUD], "{refusal:?}: once");
    }

    // Apple took none of it: the phone has no activity, it was swiped away, or it is too old.
    let mut api = quick(Alerting::NOT_TAKEN).await;
    api.asks_to_run("pnpm test");
    api.idle(TOLD).await;
    assert_eq!((api.alerts(), api.rung()), (1, vec![ALOUD]));
    api.idle(LONG).await;
    assert_eq!(api.rung(), [ALOUD]);
}

/// The server has three seconds; what it says later changes nothing.
#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_answer_in_three_seconds_is_not_waited_for() {
    for (seconds, is_taken) in [(30, true), (30, false), (4, true)] {
        let mut api = quick(Alerting::TAKEN).await;
        api.harness.server.set_alerting(Alerting::Known {
            is_taken,
            after: Duration::from_secs(seconds),
        });
        api.asks_to_run("pnpm test");
        let asked = Instant::now();
        api.idle(TOLD).await;
        assert_eq!((api.alerts(), api.rung()), (1, Vec::new()), "it is held");
        api.idle(Duration::from_secs(4)).await;
        assert_eq!(api.rung(), [ALOUD]);
        let waited = api.harness.server.pushed_at()[0] - asked;
        assert_eq!(waited.as_secs(), 8);
        api.idle(LONG).await;
        assert_eq!(api.rung(), [ALOUD], "{seconds} s, {is_taken}: once");
    }

    // One that takes its time within them is.
    let mut api = quick(Alerting::Known {
        is_taken: true,
        after: Duration::from_millis(2_500),
    })
    .await;
    api.asks_to_run("pnpm test");
    api.idle(Duration::from_secs(8)).await;
    assert_eq!(api.rung(), [QUIET]);
}

/// An older server refuses a word it does not know, so it hears none until it said it knows it.
#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_say_it_knows_is_asked_nothing() {
    let mut api = quick(Alerting::Unknown).await;
    api.asks_to_run("pnpm test");
    api.idle(TOLD).await;
    assert_eq!(api.rung(), [ALOUD]);
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(
        api.last_summary().y.map(|need| need.act),
        Some(LIVE_ACT_ALLOW | LIVE_ACT_DENY)
    );
    api.idle(LONG).await;
    assert_eq!(api.rung(), [ALOUD]);
    assert!(api.hurried().iter().all(Option::is_none));

    // It is brought up to date: the next one rings there.
    api.harness.server.set_alerting(Alerting::TAKEN);
    api.replies("Running the tests");
    api.idle(Duration::from_secs(40)).await;
    api.asks("request-2", "pnpm lint");
    api.idle(TOLD).await;
    assert_eq!(api.alerts(), 1);
    assert_eq!(api.rung().last(), Some(&QUIET));
}

/// The server went back to a version that knows nothing of it: this one rings, the summary goes
/// again as it takes it, and it is asked no more.
#[tokio::test(start_paused = true)]
async fn a_server_that_went_back_is_told_as_it_was_before() {
    let mut api = quick(Alerting::TAKEN).await;
    api.harness.server.set_alerting(Alerting::Unknown);
    api.asks_to_run("pnpm test");
    api.idle(TOLD).await;
    assert_eq!(api.rung(), [ALOUD]);
    api.idle(Duration::from_secs(2)).await;
    assert_eq!(api.hurried(), [None, Some(Hurry::Alert), None]);
    let need = api.last_summary().y.expect("a need");
    assert_eq!(need.q.as_deref(), Some("pnpm test"));
    api.replies("Running the tests");
    api.idle(Duration::from_secs(40)).await;
    api.asks("request-2", "pnpm lint");
    api.idle(LONG).await;
    let hurried = api.hurried();
    assert!(hurried[2..].iter().all(Option::is_none), "{hurried:?}");
    assert_eq!(api.rung(), [ALOUD, GONE, ALOUD]);
}

/// The server takes nothing for a while: neither does it from a phone given the feature since.
#[tokio::test(start_paused = true)]
async fn a_phone_given_the_feature_while_the_server_takes_nothing_waits_as_well() {
    let mut api = given(&["crew2"], Alerting::TAKEN).await;
    let off = LiveRefusal::Off(Duration::from_secs(30 * 60));
    api.harness.server.refuse_next_live(off);
    api.replies("Reading the tests");
    api.passes(2).await;
    let asked = json!({"chat": {"protocol": 1}, "features": ["quickApprove"]});
    api.call("computer.get", asked).await.unwrap();
    api.asks_to_run("pnpm test");
    api.idle(LONG).await;
    assert_eq!((api.lives().len(), api.rung()), (1, vec![ALOUD]));
    api.idle(Duration::from_secs(12 * 60)).await;
    assert_eq!(
        api.hurried(),
        [None, None],
        "it goes once the while is over"
    );
    assert!(api.last_summary().y.is_some());
    assert_eq!(api.rung(), [ALOUD]);
}

/// A phone that takes no notifications is not alerted to what it has none of; what it shows is
/// brought up to date all the same.
#[tokio::test(start_paused = true)]
async fn a_phone_told_of_nothing_is_not_alerted() {
    let mut api = quick(Alerting::TAKEN).await;
    let prefs = json!({"language": "en", "isDetailed": true, "kinds": ["finished"]});
    api.call("push.setPrefs", prefs).await.unwrap();
    api.idle(Duration::from_secs(2)).await;
    api.asks_to_run("pnpm test");
    api.idle(Duration::from_secs(8)).await;
    assert_eq!((api.alerts(), api.told().len()), (0, 0));
    assert_eq!(api.hurried(), [None, Some(Hurry::Now)]);
    assert_eq!(api.last_summary().y.map(|need| need.act), Some(0));
}

/// Commands that run a script: what it says is not in them, and a phone shows them alone. By the
/// person's decision each is decided there like any other command.
const SCRIPTS: [&str; 4] = [
    "bash check.sh",
    "sh check.sh",
    "python3 check.py",
    "./check.sh",
];

/// 允許 stands beside each, on the activity and on the notification, on a phone of any age;
/// pressed, it allows that very command.
#[tokio::test(start_paused = true)]
async fn a_command_that_runs_a_script_is_allowed_there_like_any_other() {
    let of_each = |feature| SCRIPTS.map(|command| (feature, command));
    for (feature, command) in ["quickApprove", "crew2"].into_iter().flat_map(of_each) {
        let mut api = given(&[feature], Alerting::TAKEN).await;
        api.replies("Reading the tests");
        api.passes(2).await;
        api.asks_to_run(command);
        api.passes(8).await;
        let told = api.told().remove(0);
        assert!(told.actions.allow && told.actions.deny, "{command}");
        let Some(PushMessageDetail::Command { command: said, .. }) = &told.detail else {
            panic!("an approval says its command");
        };
        assert_eq!((said.text.as_str(), said.is_cut), (command, false));
        let need = api.last_summary().y.expect("a need");
        let both = LIVE_ACT_ALLOW | LIVE_ACT_DENY;
        assert_eq!((need.q.as_deref(), need.act), (Some(command), both));

        // Both answer with what the notification showed.
        let answer = need.ans.expect("an answer");
        assert_eq!(answer.s, Some(SeenDigest::of(&told).to_hex()));
        let allows = json!({"kind": "answer", "card": answer.k,
            "answer": {"kind": "permission", "decision": "allow"}});
        let mut pressed = crate::remote::tests::api::command("k1", allows.clone());
        pressed["seen"] = json!(answer.s);
        api.call("chat.command", pressed).await.unwrap();
        let (_, taken) = api.chats.commands().pop().expect("it was taken");
        assert_eq!(json!(taken.action), allows, "{command}");
        let card = api.chats.checked().pop().expect("a check").card;
        assert_eq!(card, Some(permission("request-1", command).card.ask));
    }
}

/// One longer than they show is not, like any other command: the activity has less room than the
/// notification.
#[tokio::test(start_paused = true)]
async fn a_script_with_more_behind_it_than_they_show_is_not_allowed_there() {
    let command = |units: usize| format!("bash check.sh {}", "x".repeat(units - 14));
    // How long it is, whether the notification offers 允許, and whether the activity does.
    for (units, in_notification, on_activity) in [
        (200, true, true),
        (201, true, false),
        (244, true, false),
        (245, false, false),
    ] {
        let mut api = quick(Alerting::TAKEN).await;
        api.asks_to_run(&command(units));
        api.passes(8).await;
        let told = api.told().remove(0);
        let offered = (told.actions.allow, told.actions.deny);
        assert_eq!(offered, (in_notification, true), "{units}");
        let need = api.last_summary().y.expect("a need");
        let allow = if on_activity { LIVE_ACT_ALLOW } else { 0 };
        assert_eq!(need.act, allow | LIVE_ACT_DENY, "{units}");
        let seen = need.ans.expect("an answer").s;
        assert_eq!(seen.is_some(), on_activity, "{units}");
    }
}
