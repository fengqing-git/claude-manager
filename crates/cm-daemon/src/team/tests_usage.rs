//! What `helpers` says of an account's usage: a share Claude Code said once holds until its
//! window resets, and one it never said reads "not read yet" rather than a bare null.

use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::fixture;
use crate::team::listing::UNREAD;
use crate::team::quota::readings;

#[tokio::test]
async fn helpers_keeps_a_share_said_once_and_says_which_it_has_not_read() {
    let fixture = fixture().await;
    let now = Timestamp::now();
    let resets = now + SignedDuration::from_hours(3);
    let report = json!({
        "type": "assistant",
        "usage_report": {"rate_limits": {"limits": [
            {"kind": "session", "percent": 41, "resets_at": resets.to_string()},
            {"kind": "weekly_all", "percent": 12, "resets_at": (now + SignedDuration::from_hours(80)).to_string()},
        ]}},
    });
    fixture
        .linux
        .usage
        .lock()
        .unwrap()
        .insert(fixture.helper, Ok(format!("{report}\n")));
    fixture.team.ask_usage(fixture.helper).await;
    // A run's event for the same window, without its share.
    let event = json!({"type": "rate_limit_event", "rate_limit_info": {
        "status": "allowed", "resetsAt": resets.as_second(), "rateLimitType": "five_hour"}});
    let later = now + SignedDuration::from_secs(5);
    for account in [fixture.helper, fixture.other] {
        let reading = readings::from_event(&event, later).unwrap();
        fixture.team.observe_quota(account, vec![reading]).await;
    }
    let (answer, is_error) = fixture.call("helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    let lucky = &answer["helpers"][0]["usage"];
    assert_eq!(lucky["fiveHour"]["usedPercent"], 41, "{lucky}");
    assert_eq!(lucky["weekly"]["usedPercent"], 12, "{lucky}");
    assert!(lucky["fiveHour"].get("unread").is_none(), "{lucky}");
    let other = &answer["helpers"][1]["usage"];
    assert_eq!(other["fiveHour"]["usedPercent"], json!(null), "{other}");
    assert_eq!(other["fiveHour"]["unread"], UNREAD, "{other}");
    assert!(
        other["fiveHour"]["resetsAt"].is_string(),
        "its reset is known: {other}"
    );
    assert_eq!(
        other["weekly"],
        json!({"usedPercent": null, "unread": UNREAD}),
        "no weekly reading at all: {other}"
    );
}
