use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::auth::fake::FakeClaudeVersion;

const SEAT: &str = "seat@example.com";
const SECOND: &str = "second@example.com";
const EVENTS: &str = "/v1/monitoring/events";

fn taken(version: &str, seen: usize) -> FakeClaudeVersion {
    FakeClaudeVersion {
        version: version.into(),
        seen,
    }
}

async fn reporting() -> (FakeAccountServer, Client) {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT, SECOND]);
    (server, client)
}

#[tokio::test]
async fn takes_each_valid_version_for_the_callers_seats_in_present() {
    let (server, client) = reporting().await;
    let answer: Value = client
        .post(
            EVENTS,
            json!({
                "present": [SEAT, SECOND, "not-listed@example.com"],
                "claude": [
                    {"email": " Seat@Example.com ", "version": "2.1.327"},
                    {"email": SEAT, "version": "2.1.400"},
                    {"email": SECOND, "version": "2.1.327", "extra": 1},
                ],
            }),
        )
        .await
        .ok();
    assert_eq!(answer, json!({"accepted": 0, "dropped": 0}));
    assert_eq!(
        server.claude_version(SEAT),
        Some(taken("2.1.327", 1)),
        "the first valid entry per seat"
    );
    assert_eq!(
        server.claude_version(SECOND),
        None,
        "exactly email and version"
    );

    for skipped in [
        json!({"email": SECOND, "version": " 2.1.327"}),
        json!({"email": SECOND, "version": "2.1.327 (Claude Code)"}),
        json!({"email": SECOND, "version": "2.1"}),
        json!({"email": SECOND, "version": "２.1.327"}),
        json!({"email": SECOND, "version": format!("9999.9999.999999-{}", "a".repeat(32))}),
        json!({"email": SECOND, "version": null}),
        json!({"email": SECOND}),
        json!({"email": "not an address", "version": "2.1.327"}),
        json!("2.1.327"),
    ] {
        client
            .post(EVENTS, json!({"present": [SECOND], "claude": [skipped]}))
            .await
            .ok::<Value>();
        assert_eq!(server.claude_version(SECOND), None, "{skipped}");
    }
    client
        .post(
            EVENTS,
            json!({"present": [SECOND], "claude": [{"email": SECOND, "version": "2.1.327-beta.1"}]}),
        )
        .await
        .ok::<Value>();
    assert_eq!(
        server.claude_version(SECOND),
        Some(taken("2.1.327-beta.1", 1))
    );
    assert_eq!(
        server.monitoring_reports().last().unwrap().claude,
        [json!({"email": SECOND, "version": "2.1.327-beta.1"})]
    );
}

#[tokio::test]
async fn refuses_more_versions_than_seats_and_drops_seats_not_present() {
    let (server, client) = reporting().await;
    client
        .post(
            EVENTS,
            json!({
                "present": [SEAT],
                "claude": [
                    {"email": SEAT, "version": "2.1.327"},
                    {"email": SECOND, "version": "2.1.327"},
                ],
            }),
        )
        .await
        .fails(400, "invalid_request");
    assert_eq!(server.claude_version(SEAT), None, "the whole request");
    client
        .post(
            EVENTS,
            json!({"present": [SEAT], "claude": [{"email": SECOND, "version": "2.1.327"}]}),
        )
        .await
        .ok::<Value>();
    assert_eq!(server.claude_version(SECOND), None, "not in present");
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| report.claude.len() <= 1)
    );
}

#[tokio::test]
async fn as_a_server_from_before_versions_it_refuses_any_report_with_them() {
    let (server, client) = reporting().await;
    server.set_monitoring_takes_claude(false);
    for claude in [json!([{"email": SEAT, "version": "2.1.327"}]), json!([])] {
        client
            .post(EVENTS, json!({"present": [SEAT], "claude": claude}))
            .await
            .fails(400, "invalid_request");
    }
    let answer: Value = client.post(EVENTS, json!({"present": [SEAT]})).await.ok();
    assert_eq!(
        answer,
        json!({"accepted": 0, "dropped": 0}),
        "the rest alone is taken"
    );
    assert_eq!(server.claude_version(SEAT), None);
    assert_eq!(server.monitoring_reports().len(), 1);
}
