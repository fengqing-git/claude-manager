use jiff::SignedDuration;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

const SEAT: &str = "seat@example.com";
const EVENTS: &str = "/v1/monitoring/events";

async fn present(client: &Client, seats: &[&str]) -> Value {
    client
        .post(EVENTS, json!({ "present": seats }))
        .await
        .ok::<Value>()
}

#[tokio::test]
async fn tells_about_seats_due_within_the_lead_days_and_after() {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT, "later@example.com"]);
    server.set_mailbox_renewal_floor("0.1.0");
    let answer = present(&client, &[SEAT]).await;
    assert!(answer.get("renewals").is_none() && answer.get("reminder").is_none());

    let expires = server.now() + SignedDuration::from_hours(2 * 24 + 1);
    server.set_mailbox_expiry(SEAT, Some(expires));
    server.set_mailbox_expiry(
        "later@example.com",
        Some(server.now() + SignedDuration::from_hours(10 * 24)),
    );
    let answer = present(&client, &[SEAT, "later@example.com"]).await;
    assert_eq!(
        answer["renewals"],
        json!([{"email": SEAT, "expiresAt": expires.to_string(), "expired": false, "daysLeft": 2}])
    );
    assert_eq!(answer["reminder"]["intervalMinutes"], 30);

    server.set_mailbox_expiry(SEAT, Some(server.now() - SignedDuration::from_hours(1)));
    let answer = present(&client, &[SEAT]).await;
    assert_eq!(answer["renewals"][0]["expired"], true);
    assert_eq!(answer["renewals"][0]["daysLeft"], -1);

    server.set_mailbox_expiry(SEAT, None);
    assert!(present(&client, &[SEAT]).await.get("renewals").is_none());
}

#[tokio::test]
async fn older_apps_are_not_told() {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_mailbox_expiry(SEAT, Some(server.now()));
    // The test client says it is 0.1.0, below the server's floor.
    assert_eq!(
        present(&client, &[SEAT]).await,
        json!({"accepted": 0, "dropped": 0})
    );
}
