//! 協作 rings on the phone's activity too: a member's command is there whole with both answers,
//! whoever the member runs on, and with nothing the member or 駕駛員 said of it; a command that is
//! not to be decided there says so. As one daemon goes and the next starts: `next.rs`.

use cm_proto::CrewEventKind;
use cm_remote::PushCrewNeed;
use pretty_assertions::assert_eq;

use super::whole::{SAID_OF_IT, Whole, asks_for};
use super::*;
use crate::crew::tests::{Fixture, fixture};
use crate::remote::accounts::NoAccounts;
use crate::remote::push::Away;

pub(super) const PUSH: &str = "git push origin main";
const BOTH: u8 = LIVE_ACT_ALLOW | LIVE_ACT_DENY;

/// A phone with every switch, given `features` and told of `fixture`'s crew with its detail; the
/// goal's 駕駛員 is at work, so that the server said by now what it knows.
pub(super) async fn told_of(fixture: &Fixture, features: &[&str], alerting: Alerting) -> Api {
    let mut api = connected_at(
        Arc::new(NoAccounts::default()),
        Whole::of(fixture),
        Arc::new(Away),
    )
    .await;
    api.harness.server.set_alerting(alerting);
    api.switches(true, true).await;
    api.detail(true).await;
    let asked = json!({"chat": {"protocol": 1}, "features": features});
    let described = api.call("computer.get", asked).await.unwrap();
    assert_eq!(described["features"], json!(features), "{described}");
    // So that the server said by now what it knows.
    api.replies("Reading the tests");
    api.passes(2).await;
    assert!(!api.lives().is_empty());
    api
}

impl Api {
    async fn detail(&mut self, is_detailed: bool) {
        let prefs = json!({"language": "zh-Hans", "isDetailed": is_detailed,
            "kinds": ["needsYou"]});
        self.call("push.setPrefs", prefs).await.unwrap();
    }

    /// What of 協作 the activity says needs the person now.
    fn need(&self) -> cm_remote::live::LiveNeed {
        self.last_summary().y.expect("a need")
    }

    /// The person decides on the phone.
    pub(super) async fn decides(&mut self, task: &str, question: &str, approve: bool) {
        let decision = json!({"task": task, "question": question, "approve": approve});
        self.call("crew.approve", decision).await.unwrap();
    }
}

/// Every text of a notification and its ids; its `Debug` leaves them out.
fn words_of(message: &PushMessage) -> String {
    let mut words = vec![message.title.text.clone(), message.fallback.clone()];
    match &message.detail {
        None => {}
        Some(PushMessageDetail::Command {
            tool,
            command,
            explanation,
        }) => words.extend([tool, command, explanation].map(|said| said.text.clone())),
        Some(PushMessageDetail::Question { first, .. }) => words.push(first.text.clone()),
        Some(other) => panic!("nobody reads the words of {other:?}"),
    }
    words.extend(message.words.iter().map(|line| line.text.clone()));
    if let Some(crew) = &message.crew {
        words.extend(crew.member.iter().map(|member| member.text.clone()));
        words.extend(crew.question.clone());
    }
    words.join("\n")
}

/// Claude's member and Codex's go the same way: the whole command, on the activity and in the
/// notification, with both answers and nothing that was said of it.
#[tokio::test(start_paused = true)]
async fn a_members_command_is_decided_from_the_activity_whoever_it_runs_on() {
    for (member, features, provider) in [
        ("Front", &["codex", "quickApprove"][..], Provider::Claude),
        ("Back", &["codex", "quickApprove"], Provider::Codex),
        // It is told nothing it does not know.
        ("Back", &["quickApprove"], Provider::Claude),
    ] {
        let mut fixture = fixture().await;
        fixture.add_codex_member().await;
        let mut api = told_of(&fixture, features, Alerting::TAKEN).await;
        let task = fixture.start(member).await;
        let question = asks_for(&fixture, &task, PUSH).await;
        api.passes(6).await;
        assert_eq!((api.alerts(), api.rung()), (1, vec![QUIET]), "{member}");

        let told = api.told().remove(0);
        assert_eq!(
            (told.kind, told.provider),
            (PushMessageKind::CrewTask, provider)
        );
        let of = told.crew.as_ref().unwrap();
        assert_eq!(of.need, Some(PushCrewNeed::Command));
        assert_eq!(of.question.as_deref(), Some(question.as_str()));
        assert_eq!(of.task.as_deref(), Some(task.as_str()));
        assert!(told.actions.allow && told.actions.deny);
        let Some(PushMessageDetail::Command { command, .. }) = &told.detail else {
            panic!("it says the command");
        };
        assert_eq!((command.text.as_str(), command.is_cut), (PUSH, false));

        let need = api.need();
        assert_eq!((need.k, need.c), (LiveNeedKind::Crew, Some(22)));
        assert_eq!(need.pv, provider, "{member}, {features:?}");
        assert_eq!(need.w.as_deref(), Some(member));
        assert_eq!(need.t.as_deref(), Some(task.as_str()));
        assert_eq!(need.h.as_deref(), Some("Do it"));
        assert_eq!((need.q.as_deref(), need.act), (Some(PUSH), BOTH));
        let answer = need.ans.clone().unwrap();
        assert_eq!(answer.q.as_deref(), Some(question.as_str()));
        assert!(told.collapse_id.ends_with(&format!(".{}", answer.ct)));
        let empty = [&answer.a, &answer.c, &answer.k].map(String::as_str);
        assert_eq!((empty, answer.s), (["", "", ""], None));

        api.passes(60).await;
        assert_eq!(api.rung(), [QUIET, ALOUD], "nobody dealt with it");
        let mut said: Vec<String> = api.told().iter().map(words_of).collect();
        assert!(said.iter().all(|said| said.contains(PUSH)), "{said:?}");
        for submission in api.lives() {
            said.push(serde_json::to_string(&api.summary(&submission)).unwrap());
        }
        assert!(said.last().unwrap().contains(PUSH));
        for said in &said {
            for mark in SAID_OF_IT {
                assert!(!said.contains(mark), "{mark} went out in {said}");
            }
        }

        // Approved on the phone: it is off the activity at once and rings no more.
        api.decides(&task, &question, true).await;
        let decided = Instant::now();
        api.passes(2).await;
        assert_eq!(api.hurried().last(), Some(&Some(Hurry::Now)));
        let at = *api.harness.server.lives_at().last().unwrap();
        assert!(at - decided <= Duration::from_secs(1));
        assert!(api.last_summary().y.is_none());
        api.idle(LONG).await;
        assert_eq!(api.rung(), [QUIET, ALOUD, GONE]);
        assert!(fixture.view(&task).await.question.is_none());
    }
}

/// A command that runs a script is decided there like any other, by the person's decision, and
/// that very command is approved, whoever the member runs on.
#[tokio::test(start_paused = true)]
async fn a_members_script_is_decided_there_like_any_other_command() {
    let mut fixture = fixture().await;
    fixture.add_codex_member().await;
    let mut api = told_of(&fixture, &["codex", "quickApprove"], Alerting::TAKEN).await;
    for member in ["Front", "Back"] {
        let task = fixture.start(member).await;
        for command in SCRIPTS {
            let question = asks_for(&fixture, &task, command).await;
            api.passes(8).await;
            let told = api.told().pop().unwrap();
            assert!(told.actions.allow && told.actions.deny, "{command}");
            let Some(PushMessageDetail::Command { command: said, .. }) = &told.detail else {
                panic!("it says the command");
            };
            assert_eq!((said.text.as_str(), said.is_cut), (command, false));
            let need = api.need();
            assert_eq!((need.q.as_deref(), need.act), (Some(command), BOTH));
            let asked = need.ans.unwrap().q;
            assert_eq!(asked.as_deref(), Some(question.as_str()));
            api.decides(&task, &question, true).await;
            api.passes(60).await;
        }
        let history = fixture.crew.task_detail(&task).await.unwrap().history;
        let approved: Vec<&str> = history
            .iter()
            .filter(|event| event.what == CrewEventKind::Approved)
            .filter_map(|event| event.text.as_deref())
            .collect();
        assert_eq!(approved, SCRIPTS, "{member}");
    }
}

/// 允許 stands only beside the whole of a command that a line of the phone shows as it is. What
/// is not decided there is told without a word of it.
#[tokio::test(start_paused = true)]
async fn a_command_is_allowed_only_where_all_of_it_is_read() {
    let long = |start: &str, bytes: usize| start.to_owned() + &"x".repeat(bytes - start.len());
    // The command, whether the notification offers 允許, and whether the activity does.
    let cases = [
        (PUSH.to_owned(), true, true),
        (long("echo ", 200), true, true),
        (long("echo ", 201), true, false),
        (long("echo ", 250), true, false),
        (long("echo ", 251), false, false),
        (long("echo ", 513), false, false),
        ("git status\ngit push".to_owned(), false, false),
        ("cat \u{627} > \u{628}".to_owned(), false, false),
        ("make && bash run.sh".to_owned(), true, true),
        (long("bash run.sh ", 201), true, false),
        (long("bash run.sh ", 251), false, false),
    ];
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let task = fixture.start("Front").await;
    for (command, in_notification, on_activity) in cases {
        let question = asks_for(&fixture, &task, &command).await;
        api.passes(8).await;
        let told = api.told().pop().unwrap();
        assert!(told.actions.deny, "{command}");
        assert_eq!(told.actions.allow, in_notification, "{command}");
        assert_eq!(told.detail.is_some(), in_notification, "{command}");
        let need = api.need();
        assert_eq!(need.c, Some(22), "{command}");
        let act = if on_activity { BOTH } else { LIVE_ACT_DENY };
        assert_eq!(need.act, act, "{command}");
        let shown = on_activity.then_some(command.as_str());
        assert_eq!((need.q.as_deref(), need.qc), (shown, false));
        assert_eq!(need.ans.unwrap().q.as_deref(), Some(question.as_str()));
        if !in_notification {
            assert!(!words_of(&told).contains(&command), "{command}");
        }
        api.decides(&task, &question, false).await;
        api.passes(60).await;
    }
}

/// Without its detail the phone gets no word of the command and no 允許; one that may not decide
/// a member's command is offered nothing at all.
#[tokio::test(start_paused = true)]
async fn a_phone_without_detail_or_a_switch_is_offered_less() {
    for (is_detailed, can_answer, can_use_full_access, act) in [
        (false, true, true, LIVE_ACT_DENY),
        (true, false, false, 0),
        (true, true, false, 0),
    ] {
        let fixture = fixture().await;
        let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
        api.detail(is_detailed).await;
        if !(can_answer && can_use_full_access) {
            api.switches(can_answer, can_use_full_access).await;
        }
        let task = fixture.start("Front").await;
        asks_for(&fixture, &task, PUSH).await;
        api.passes(8).await;
        assert_eq!(api.rung(), [QUIET], "it rings all the same");
        let told = &api.told()[0];
        let offered = (told.actions.allow, told.actions.deny);
        assert_eq!(offered, (false, act != 0), "{is_detailed}");
        assert_eq!(told.detail, None);
        let need = api.need();
        assert_eq!((need.act, need.q.as_ref()), (act, None));
        assert_eq!(need.ans.is_some(), act != 0);
        let named = (need.h.is_some(), need.w.is_some());
        assert_eq!(named, (is_detailed, is_detailed));
        let said = format!("{}\n{}", words_of(told), json!(need));
        assert!(!said.contains(PUSH), "{said}");
    }
}

/// A member asks its next question once the last was answered, which does not wait for the
/// thirty seconds; whatever came last is first on the activity.
#[tokio::test(start_paused = true)]
async fn the_next_question_comes_at_once_and_the_newest_first() {
    let mut fixture = fixture().await;
    fixture.add_codex_member().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let front = fixture.start("Front").await;
    for (nth, command) in ["git fetch", "git merge main", PUSH].iter().enumerate() {
        let question = asks_for(&fixture, &front, command).await;
        let asked = Instant::now();
        api.idle(Duration::from_millis(5_500)).await;
        assert_eq!((api.alerts(), api.rung()), (nth + 1, vec![QUIET; nth + 1]));
        let waited = *api.harness.server.pushed_at().last().unwrap() - asked;
        assert!(waited < Duration::from_secs(6), "{waited:?}");
        assert_eq!(api.need().q.as_deref(), Some(*command));
        if *command != PUSH {
            api.decides(&front, &question, true).await;
        }
    }

    let back = fixture.start("Back").await;
    let later = asks_for(&fixture, &back, "cargo test").await;
    api.passes(6).await;
    assert_eq!((api.alerts(), api.rung()), (4, vec![QUIET; 4]));
    assert_eq!(api.need().t, Some(back.clone()));
    // Decided, the one before it is what needs the person; it rang already.
    api.decides(&back, &later, false).await;
    api.passes(2).await;
    assert_eq!((api.need().t, api.alerts()), (Some(front), 4));
    assert_eq!(api.hurried().last(), Some(&Some(Hurry::Now)));

    // Whether a conversation asks or a member, the last of them is first.
    api.asks_to_run("pnpm test");
    api.passes(6).await;
    let need = api.need();
    assert_eq!((need.k, need.i), (LiveNeedKind::Approval, 0));
    asks_for(&fixture, &back, "cargo clippy").await;
    api.passes(6).await;
    let need = api.need();
    assert_eq!((need.k, need.i), (LiveNeedKind::Crew, 0));
    assert_eq!(need.q.as_deref(), Some("cargo clippy"));
    assert_eq!(api.alerts(), 6);
}

/// Anything else of 協作's that needs the person rings there as well, and is answered in the app.
#[tokio::test(start_paused = true)]
async fn a_question_and_a_goals_need_ring_there_too() {
    let fixture = fixture().await;
    let mut api = told_of(&fixture, &["quickApprove"], Alerting::TAKEN).await;
    let task = fixture.start("Front").await;
    let ask = json!({"question": "SQLite or Postgres?", "to": "you"});
    fixture.member(&task, "ask", ask).await.unwrap();
    api.passes(6).await;
    assert_eq!((api.alerts(), api.rung()), (1, vec![QUIET]));
    let need = api.need();
    assert_eq!(need.c, Some(PushCrewNeed::Question.code()));
    assert_eq!(need.q.as_deref(), Some("SQLite or Postgres?"));
    assert_eq!((need.t, need.h, need.act, need.ans), (None, None, 0, None));
    api.passes(60).await;
    assert_eq!(api.rung(), [QUIET, ALOUD]);

    // The phone shows the task as the next one's minute is over.
    let other = fixture.start("Codex").await;
    let ask = json!({"question": "Ship it now?", "to": "you"});
    fixture.member(&other, "ask", ask).await.unwrap();
    api.passes(30).await;
    assert_eq!((api.alerts(), api.rung().len()), (2, 3));
    let shown = json!({"task": other});
    api.call("viewer.visible", shown).await.unwrap();
    api.idle(LONG).await;
    assert_eq!(api.rung(), [QUIET, ALOUD, QUIET]);
}

/// Where the server took no alert or knows none, the notification makes its sound, once, and the
/// activity offers both answers all the same.
#[tokio::test(start_paused = true)]
async fn a_server_that_did_not_alert_lets_a_members_command_ring_once() {
    for alerting in [Alerting::NOT_TAKEN, Alerting::Unknown] {
        let fixture = fixture().await;
        let mut api = told_of(&fixture, &["quickApprove"], alerting).await;
        let task = fixture.start("Front").await;
        asks_for(&fixture, &task, PUSH).await;
        api.passes(8).await;
        assert_eq!(api.rung(), [ALOUD], "{alerting:?}");
        assert_eq!(
            (api.need().q.as_deref(), api.need().act),
            (Some(PUSH), BOTH)
        );
        api.idle(LONG).await;
        assert_eq!(api.rung(), [ALOUD], "{alerting:?}: once");
    }
}
