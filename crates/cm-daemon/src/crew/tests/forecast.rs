//! When a member's usage runs out at the rate it is used, and the 駕駛員's word of it
//! (`docs/crew.md`〈額度快用完〉).

use cm_proto::{TeamMemberRef, TeamQuotaReading, TeamQuotaSource, TeamQuotaWindow};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::fixture;

/// 0H0GCZE6-10.
#[tokio::test(start_paused = true)]
async fn a_window_running_out_within_the_hour_is_told_once_with_the_cards_that_have_room() {
    let fixture = fixture().await;
    let agent = TeamMemberRef::Agent("a0001".into());
    let now = Timestamp::now();
    let resets_at = now + SignedDuration::from_hours(3);
    for (ago, used) in [(20, 30), (10, 40), (0, 50)] {
        let reading = TeamQuotaReading {
            window: TeamQuotaWindow::FiveHour,
            minutes: Some(300),
            name: None,
            source: Some(TeamQuotaSource::AgentCommand),
            used_percent: Some(used),
            resets_at: Some(resets_at),
            is_limited: false,
            is_stale: false,
            observed_at: now - SignedDuration::from_mins(ago),
            runs_out_at: None,
        };
        fixture.team.observe_readings(&agent, vec![reading]).await;
    }
    // 20 points in 20 minutes: the 50 left go in 50 minutes.
    let forecasts = fixture
        .crew
        .forecasts_of(&agent.clone().into(), Timestamp::now());
    let runs_out_at = forecasts[0].runs_out_at.unwrap();
    assert_eq!(runs_out_at.duration_since(now).as_mins(), 50);

    let task = fixture.start("Codex").await;
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    fixture.read_news().await;
    fixture.crew.watch_quota().await;
    let news = fixture.read_news().await;
    assert!(
        news.contains("Codex (Codex) runs out of its 5-hour usage at about"),
        "{news}"
    );
    assert!(news.contains("Cards with room now: Front."), "{news}");
    fixture.crew.watch_quota().await;
    assert!(
        !fixture.news().contains("runs out"),
        "once per window and reset"
    );

    let members = fixture.lead("members", json!({})).await.unwrap();
    let codex = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|member| member["name"] == "Codex")
        .unwrap();
    assert!(codex["usage"][0]["runs_out_at"].is_string(), "{codex}");
}
