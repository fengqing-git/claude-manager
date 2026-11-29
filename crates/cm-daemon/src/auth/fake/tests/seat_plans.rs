use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::auth::fake::FakeSeatPlan;

const SEAT: &str = "seat@example.com";
const SECOND: &str = "second@example.com";
const EVENTS: &str = "/v1/monitoring/events";

fn plan(name: Option<&str>, seat_tier: Option<&str>, seen: usize) -> FakeSeatPlan {
    FakeSeatPlan {
        name: name.map(str::to_owned),
        seat_tier: seat_tier.map(str::to_owned),
        billing_type: None,
        rate_tier: None,
        seen,
    }
}

async fn reporting() -> (FakeAccountServer, Client) {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT, SECOND]);
    (server, client)
}

#[tokio::test]
async fn takes_each_valid_plan_for_the_callers_seats_in_present() {
    let (server, client) = reporting().await;
    let answer: Value = client
        .post(
            EVENTS,
            json!({
                "present": [SEAT, SECOND, "not-listed@example.com", "fourth@example.com"],
                "plans": [
                    {
                        "email": " Seat@Example.com ",
                        "name": " Team\u{200B}",
                        "seatTier": "team_premium",
                        "rateTier": " default_claude_max_5x\u{FEFF}",
                    },
                    {"email": SEAT, "name": "Max"},
                    {"email": SECOND, "name": "Team", "unknown": 1},
                    {"email": "not-listed@example.com", "name": "Pro"},
                ],
            }),
        )
        .await
        .ok();
    assert_eq!(
        answer,
        json!({"accepted": 0, "dropped": 0}),
        "the answer is as before"
    );
    assert_eq!(
        server.seat_plan(SEAT),
        Some(FakeSeatPlan {
            rate_tier: Some("default_claude_max_5x".into()),
            ..plan(Some("Team"), Some("team_premium"), 1)
        }),
        "the first valid entry per seat"
    );
    assert_eq!(
        server.seat_plan(SECOND),
        None,
        "an unknown field skips the entry"
    );

    for skipped in [
        json!({"email": SECOND, "name": "n".repeat(65)}),
        json!({"email": SECOND, "seatTier": "t".repeat(33)}),
        json!({"email": SECOND, "billingType": 5}),
        json!({"email": SECOND, "rateTier": "t".repeat(33)}),
        json!({"email": "not an address", "name": "Team"}),
        json!("Team"),
    ] {
        client
            .post(EVENTS, json!({"present": [SECOND], "plans": [skipped]}))
            .await
            .ok::<Value>();
        assert_eq!(server.seat_plan(SECOND), None, "{skipped}");
    }

    // Each entry is the whole plan: what it leaves out becomes null.
    client
        .post(
            EVENTS,
            json!({"present": [SEAT], "plans": [{"email": SEAT, "name": "Team"}]}),
        )
        .await
        .ok::<Value>();
    assert_eq!(server.seat_plan(SEAT), Some(plan(Some("Team"), None, 2)));
    // Only for seats in this request's present.
    client
        .post(
            EVENTS,
            json!({"present": [SECOND], "plans": [{"email": SEAT, "name": "Max"}]}),
        )
        .await
        .ok::<Value>();
    assert_eq!(
        server.seat_plan(SEAT).unwrap().name.as_deref(),
        Some("Team")
    );
}

#[tokio::test]
async fn refuses_a_list_that_is_not_one_or_longer_than_present() {
    let (server, client) = reporting().await;
    let two = json!([{"email": SEAT, "name": "Team"}, {"email": SECOND, "name": "Team"}]);
    client
        .post(EVENTS, json!({"present": [SEAT], "plans": two}))
        .await
        .fails(400, "invalid_request");
    client
        .post(EVENTS, json!({"present": [SEAT], "plans": {"email": SEAT}}))
        .await
        .fails(400, "invalid_request");
    assert_eq!(server.seat_plan(SEAT), None);
    assert!(server.monitoring_reports().is_empty(), "nothing is kept");
}

#[tokio::test]
async fn ignores_plans_for_a_seat_bound_to_someone_else() {
    let (server, client) = reporting().await;
    client
        .post(EVENTS, json!({"present": [SEAT]}))
        .await
        .ok::<Value>();
    server.create_user("other@example.com");
    let other = Client::new(&server);
    let auth = log_in(&server, &other, "other@example.com").await;
    other
        .signed_in(&auth)
        .post(
            EVENTS,
            json!({"present": [SEAT], "plans": [{"email": SEAT, "name": "Max"}]}),
        )
        .await
        .ok::<Value>();
    assert_eq!(server.seat_plan(SEAT), None);
}
