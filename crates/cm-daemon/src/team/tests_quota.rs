//! Usage quota and handovers (`docs/delegation.md`〈額度與自動調度〉): a 5-hour limit waits for
//! its account, a weekly one hands the work to another account that goes on in the same
//! worktree, branch and conversation, readings from runs keep new work off a nearly full
//! account, and what was read lasts across a restart.

use std::time::Duration;

use cm_proto::{
    TeamHandoverCause, TeamHistoryEntry, TeamJobState, TeamNewTask, TeamPriority, TeamQuotaState,
    TeamQuotaWindow, TeamRestReason, TeamSpeaker, TeamWaitReason,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use super::{Fixture, SESSION, fixture, result};
use crate::team::quota::Reading;
use crate::team::testing::FakeClaude;

/// A `rate_limit_event` line as `claude -p --output-format stream-json` prints it.
fn limit_event(window: &str, status: &str, utilization: f64, resets_in: SignedDuration) -> Value {
    json!({
        "type": "rate_limit_event",
        "rate_limit_info": {
            "status": status,
            "resetsAt": (Timestamp::now() + resets_in).as_second(),
            "rateLimitType": window,
            "utilization": utilization,
            "isUsingOverage": false,
        },
        "uuid": "e0000000-0000-4000-8000-000000000001",
        "session_id": SESSION,
    })
}

fn new_task(title: &str) -> TeamNewTask {
    TeamNewTask {
        title: title.into(),
        task: format!("Do {title}"),
        criteria: None,
        priority: Some(TeamPriority::Normal),
        risk: None,
        eligibility: None,
        depends_on: Vec::new(),
        base: None,
        model: None,
        effort: None,
        timeout_minutes: None,
        work: None,
        role: None,
    }
}

impl Fixture {
    /// Lets Other write the repository too.
    async fn share_with_other(&self) {
        let (folder, other) = (self.folder, self.other);
        self.store
            .call(move |store| store.grant_folder_access(folder, &[other], Timestamp::now()))
            .await
            .unwrap();
    }

    async fn run_or_none(&mut self, within: Duration) -> Option<FakeClaude> {
        tokio::time::timeout(within, self.claudes.recv())
            .await
            .ok()
            .flatten()
    }

    async fn queue_one(&self, title: &str) -> String {
        let folder = self.repo.join("src");
        self.team
            .create_tasks(
                self.main,
                folder.to_str().unwrap(),
                vec![new_task(title)],
                TeamSpeaker::Leader,
            )
            .await
            .unwrap()
            .remove(0)
            .id
    }

    async fn factory(&self, running: bool) {
        let main = self.main;
        self.store
            .call(move |store| store.set_team_factory(main, running))
            .await
            .unwrap();
    }
}

/// Lucky ends its run on a limit, as Claude Code 2.1.330 words it.
async fn hit(claude: &FakeClaude, window: &str, resets_in: SignedDuration, text: &str) {
    claude
        .say(limit_event(window, "rejected", 1.0, resets_in))
        .await;
    claude.say(result(text, true)).await;
    claude.exit(1).await;
}

#[tokio::test]
async fn a_weekly_limit_hands_the_work_to_another_account_in_the_same_conversation() {
    let mut fixture = fixture().await;
    fixture.share_with_other().await;
    let (id, claude) = fixture.started(json!({})).await;
    let before = fixture.team.job(&id).unwrap();
    hit(
        &claude,
        "seven_day",
        SignedDuration::from_hours(72),
        "You've hit your weekly limit · resets Nov 24, 9am (Asia/Taipei)",
    )
    .await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    fixture.team.schedule().await;
    let mut next = fixture
        .run_or_none(Duration::from_secs(20))
        .await
        .expect("another account goes on with the task");
    assert_eq!(next.account, fixture.other, "Other takes over");
    assert_eq!(
        next.option("--resume"),
        Some(SESSION),
        "in the same conversation"
    );
    assert_eq!(
        next.cwd,
        std::path::PathBuf::from(&before.worktree),
        "in the same worktree"
    );
    let message = next.read_input().await;
    assert!(
        message.starts_with("[Handed over from Lucky to Other]"),
        "{message}"
    );
    assert!(message.contains("weekly usage limit"), "{message}");
    assert!(
        next.env.contains(&(
            "GIT_AUTHOR_EMAIL".to_owned(),
            "other@claude-manager.invalid".to_owned()
        )),
        "Other commits as itself: {:?}",
        next.env
    );
    let job = fixture.team.job(&id).unwrap();
    assert_eq!(job.branch, before.branch, "the same branch");
    assert_eq!(job.helper, Some(fixture.other));
    assert_eq!(job.helper_name, "Other");
    let history = fixture.team.history(&id).await.unwrap();
    let handover = history
        .entries
        .iter()
        .find_map(|entry| match entry {
            TeamHistoryEntry::Reassigned(reassigned) => Some(reassigned.clone()),
            _ => None,
        })
        .expect("the handover is in the history");
    assert_eq!(handover.cause, Some(TeamHandoverCause::WeeklyLimit));
    assert!(!handover.context_lost);
    assert_eq!(handover.from.name, "Lucky");
    assert_eq!(handover.to.map(|to| to.name), Some("Other".to_owned()));
    let standing = fixture.team.standing(fixture.helper);
    assert_eq!(
        standing.limited.map(|(window, _)| window),
        Some(TeamQuotaWindow::Weekly)
    );
}

#[tokio::test]
async fn a_five_hour_limit_waits_for_the_same_account() {
    let mut fixture = fixture().await;
    fixture.share_with_other().await;
    let (id, claude) = fixture.started(json!({})).await;
    hit(
        &claude,
        "five_hour",
        SignedDuration::from_hours(2),
        "You've hit your 5-hour limit · resets 7pm (Asia/Taipei)",
    )
    .await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    fixture.team.schedule().await;
    let job = fixture.team.job(&id).unwrap();
    assert_eq!(job.helper, Some(fixture.helper), "it stays with Lucky");
    let waiting = job.waiting.expect("it says why it waits");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(TeamRestReason::Quota));
    assert_eq!(waiting.window, Some(TeamQuotaWindow::FiveHour));
    assert!(
        fixture
            .run_or_none(Duration::from_millis(300))
            .await
            .is_none(),
        "no one else starts over on it"
    );
}

#[tokio::test]
async fn a_reassigned_task_keeps_its_worktree_branch_and_conversation() {
    let mut fixture = fixture().await;
    fixture.share_with_other().await;
    let (id, claude) = fixture.started(json!({})).await;
    let before = fixture.team.job(&id).unwrap();
    claude.say(result("## Done\nFixed half of it", false)).await;
    claude.exit(0).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
    fixture.factory(false).await;
    fixture
        .team
        .send_back(&id, "Finish the other half".into(), TeamSpeaker::User)
        .await
        .unwrap();
    fixture
        .team
        .reassign(&id, None, TeamSpeaker::User)
        .await
        .unwrap();
    fixture.factory(true).await;
    fixture.team.schedule().await;
    let mut next = fixture
        .run_or_none(Duration::from_secs(20))
        .await
        .expect("someone else goes on");
    assert_eq!(next.account, fixture.other, "not Lucky again");
    assert_eq!(next.option("--resume"), Some(SESSION));
    assert_eq!(next.cwd, std::path::PathBuf::from(&before.worktree));
    let message = next.read_input().await;
    assert!(
        message.starts_with("[Handed over from Lucky to Other]"),
        "{message}"
    );
    assert!(message.contains("Finish the other half"), "{message}");
    let job = fixture.team.job(&id).unwrap();
    assert_eq!(job.branch, before.branch);
    let history = fixture.team.history(&id).await.unwrap();
    assert!(history.entries.iter().any(|entry| matches!(
        entry,
        TeamHistoryEntry::Reassigned(reassigned) if !reassigned.context_lost && reassigned.cause.is_none()
    )));
}

#[tokio::test]
async fn a_conversation_that_cannot_be_resumed_starts_over_in_the_same_worktree() {
    let mut fixture = fixture().await;
    fixture.share_with_other().await;
    let (id, claude) = fixture.started(json!({})).await;
    let before = fixture.team.job(&id).unwrap();
    hit(
        &claude,
        "seven_day",
        SignedDuration::from_hours(72),
        "You've hit your weekly limit · resets Nov 24, 9am",
    )
    .await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    fixture.team.schedule().await;
    let next = fixture.run_or_none(Duration::from_secs(20)).await.unwrap();
    assert_eq!(next.option("--resume"), Some(SESSION));
    // Other's Claude Code cannot see Lucky's conversation (its sync is off, say).
    next.output
        .send(crate::runtime::SessionOutput::Stderr(
            bytes::Bytes::from_static(
                b"No conversation found with session ID: 5f0c7d2e-1111-4a5b-9c3d-000000000001\n",
            ),
        ))
        .await
        .unwrap();
    next.exit(1).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    fixture.team.schedule().await;
    let mut again = fixture
        .run_or_none(Duration::from_secs(20))
        .await
        .expect("it starts over");
    assert_eq!(again.account, fixture.other);
    assert_eq!(again.option("--resume"), None, "a new conversation");
    assert_eq!(
        again.cwd,
        std::path::PathBuf::from(&before.worktree),
        "where the work is"
    );
    let message = again.read_input().await;
    assert!(
        message.starts_with("Fix the login test"),
        "the task itself: {message}"
    );
    assert!(
        message.contains(
            "[Handed over] Lucky worked on this task before (it reached its weekly usage limit)"
        ),
        "{message}"
    );
    assert!(
        !message.contains("Its last report"),
        "a limit message is no report: {message}"
    );
    assert_eq!(fixture.team.job(&id).unwrap().branch, before.branch);
    assert!(
        !fixture
            .linux
            .git()
            .iter()
            .filter(|argv| argv.first().is_some_and(|word| word == "worktree"))
            .any(|argv| argv.iter().any(|word| word.contains("cm/other"))),
        "no second branch"
    );
}

#[tokio::test]
async fn a_rate_limit_reading_keeps_new_work_off_a_nearly_full_account() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    let (_id, claude) = fixture.started(json!({})).await;
    claude
        .say(limit_event(
            "five_hour",
            "allowed_warning",
            0.93,
            SignedDuration::from_hours(1),
        ))
        .await;
    for _ in 0..200 {
        if fixture.team.standing(fixture.helper).state() == TeamQuotaState::NearlyFull {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let quotas = fixture.team.account_quotas().await;
    let lucky = quotas.iter().find(|quota| quota.name == "Lucky").unwrap();
    assert_eq!(lucky.state, TeamQuotaState::NearlyFull);
    assert_eq!(lucky.window, Some(TeamQuotaWindow::FiveHour));
    assert_eq!(lucky.windows[0].used_percent, Some(93));

    let second = fixture.queue_one("Second").await;
    fixture.team.schedule().await;
    assert!(
        fixture
            .run_or_none(Duration::from_millis(300))
            .await
            .is_none(),
        "Lucky finishes what it has but takes nothing new"
    );
    let waiting = fixture.team.job(&second).unwrap().waiting.unwrap();
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(TeamRestReason::Quota));
    assert_eq!(waiting.window, Some(TeamQuotaWindow::FiveHour));
}

#[tokio::test]
async fn a_report_from_another_task_does_not_end_a_reached_limit() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    let (first, claude) = fixture.started(json!({})).await;
    let second = fixture.queue_one("Second").await;
    let other_run = fixture
        .run_or_none(Duration::from_secs(20))
        .await
        .expect("Lucky takes a second task");
    hit(
        &claude,
        "five_hour",
        SignedDuration::from_hours(2),
        "You've hit your 5-hour limit · resets in 2 hours",
    )
    .await;
    fixture
        .until(&first, |job| job.state == TeamJobState::Queued)
        .await;
    // The other run reported just before the limit.
    other_run.say(result("## Done\nSecond", false)).await;
    other_run.exit(0).await;
    fixture
        .until(&second, |job| job.state == TeamJobState::Review)
        .await;
    let third = fixture.queue_one("Third").await;
    fixture.team.schedule().await;
    assert_eq!(
        fixture.team.standing(fixture.helper).state(),
        TeamQuotaState::Limited
    );
    assert!(
        fixture
            .run_or_none(Duration::from_millis(300))
            .await
            .is_none(),
        "Lucky still rests"
    );
    assert_eq!(
        fixture.team.job(&third).unwrap().state,
        TeamJobState::Queued
    );
}

#[tokio::test]
async fn a_one_line_report_that_mentions_rate_limits_is_a_report() {
    let mut fixture = fixture().await;
    let (id, claude) = fixture.started(json!({})).await;
    claude
        .say(result("Added rate limiting to the login endpoint.", false))
        .await;
    claude.exit(0).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(
        fixture.team.job(&id).unwrap().summary.as_deref(),
        Some("Added rate limiting to the login endpoint.")
    );
    assert_eq!(
        fixture.team.standing(fixture.helper).state(),
        TeamQuotaState::Available
    );
}

#[tokio::test]
async fn trying_an_account_now_lifts_its_limit_for_good_and_a_limit_it_is_still_at_comes_back() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    let (id, claude) = fixture.started(json!({})).await;
    hit(
        &claude,
        "five_hour",
        SignedDuration::from_hours(3),
        "You've hit your 5-hour limit · resets 7pm (Asia/Taipei)",
    )
    .await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    assert_eq!(
        fixture.team.standing(fixture.helper).state(),
        TeamQuotaState::Limited
    );
    let left = fixture
        .team
        .end_rest_asked(cm_proto::EndTeamRest {
            helper: Some(fixture.helper),
            agent: None,
        })
        .await
        .unwrap();
    assert!(left.is_empty(), "{left:?}");
    let standing = fixture.team.standing(fixture.helper);
    assert_eq!(standing.state(), TeamQuotaState::Available);
    assert_eq!(standing.windows[0].used_percent, None, "not read again yet");
    // Kept across a restart.
    let restarted = crate::team::Team::new(
        fixture.store.clone(),
        fixture.events.clone(),
        fixture.instances.clone(),
        std::sync::Arc::clone(&fixture.linux) as std::sync::Arc<dyn crate::team::Linux>,
        crate::team::testing::computer(&fixture.root),
        Box::new(|| cm_model::Language::En),
    );
    restarted.load_quota().await;
    assert_eq!(
        restarted.standing(fixture.helper).state(),
        TeamQuotaState::Available
    );
    // Lucky tries its task again in the same conversation, and is still out.
    let claude = fixture
        .run_or_none(Duration::from_secs(5))
        .await
        .expect("the task starts again on Lucky");
    hit(
        &claude,
        "five_hour",
        SignedDuration::from_hours(3),
        "You've hit your 5-hour limit · resets 7pm (Asia/Taipei)",
    )
    .await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    assert_eq!(
        fixture.team.standing(fixture.helper).state(),
        TeamQuotaState::Limited,
        "its run said the limit again"
    );
}

#[tokio::test]
async fn readings_last_across_a_restart() {
    let fixture = fixture().await;
    let until = Timestamp::now() + SignedDuration::from_hours(48);
    fixture
        .team
        .observe_quota(
            fixture.helper,
            vec![(
                "seven_day".to_owned(),
                Reading {
                    used_percent: Some(100),
                    resets_at: Some(until),
                    is_limited: true,
                    observed_at: Timestamp::now(),
                },
            )],
        )
        .await;
    let restarted = crate::team::Team::new(
        fixture.store.clone(),
        fixture.events.clone(),
        fixture.instances.clone(),
        std::sync::Arc::clone(&fixture.linux) as std::sync::Arc<dyn crate::team::Linux>,
        crate::team::testing::computer(&fixture.root),
        Box::new(|| cm_model::Language::En),
    );
    restarted.load_quota().await;
    let standing = restarted.standing(fixture.helper);
    assert_eq!(
        standing.limited.map(|(window, _)| window),
        Some(TeamQuotaWindow::Weekly)
    );
    assert!(standing.hands_over(Timestamp::now()));
}

#[tokio::test]
async fn idle_accounts_are_asked_for_their_usage_only_when_it_helps() {
    let fixture = fixture().await;
    // Waiting work Lucky cannot start yet: a dependency on a task not accepted.
    let folder = fixture.repo.join("src");
    let mut blocked = new_task("Blocked");
    blocked.depends_on = vec!["#1".into()];
    let mut first = new_task("First");
    first.eligibility = Some(cm_proto::TeamEligibility {
        accounts: vec![fixture.other],
        ..cm_proto::TeamEligibility::default()
    });
    fixture
        .team
        .create_tasks(
            fixture.main,
            folder.to_str().unwrap(),
            vec![first, blocked],
            TeamSpeaker::Leader,
        )
        .await
        .unwrap();
    fixture.linux.stopped.lock().unwrap().push(fixture.other);
    let now = Timestamp::now();
    assert_eq!(
        fixture.team.accounts_to_ask(now).await,
        [fixture.helper],
        "not Other, whose Linux does not run"
    );
    assert!(
        fixture.team.accounts_to_ask(now).await.is_empty(),
        "not again within ten minutes"
    );
    let report = json!({
        "type": "assistant",
        "message": {"content": [{"type": "text", "text": "Current session ..."}]},
        "usage_report": {"rate_limits": {"limits": [
            {"kind": "session", "group": "session", "percent": 41, "resets_at": (now + SignedDuration::from_hours(3)).to_string(), "severity": "normal", "is_active": true},
            {"kind": "weekly_all", "group": "weekly", "percent": 96, "resets_at": (now + SignedDuration::from_hours(80)).to_string(), "severity": "warning", "is_active": false},
        ]}},
    });
    fixture
        .linux
        .usage
        .lock()
        .unwrap()
        .insert(fixture.helper, Ok(format!("{report}\n")));
    fixture.team.ask_usage(fixture.helper).await;
    let standing = fixture.team.standing(fixture.helper);
    assert_eq!(standing.windows.len(), 2);
    assert_eq!(standing.windows[0].used_percent, Some(41));
    assert_eq!(standing.state(), TeamQuotaState::NearlyFull);
    assert_eq!(
        fixture.linux.usage_asked.lock().unwrap().as_slice(),
        [fixture.helper]
    );
}
