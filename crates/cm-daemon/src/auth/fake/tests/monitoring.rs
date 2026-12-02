use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;

const SEAT: &str = "seat@example.com";

/// Now as events carry it.
fn now_text() -> String {
    jiff::Timestamp::now()
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

fn event(kind: &str, email: &str, account: &str) -> Value {
    json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "type": kind,
        "occurredAt": now_text(),
        "email": email,
        "account": account,
        "device": DEVICE,
        "session": null,
        "project": null,
        "activity": null,
        "reason": null,
    })
}

fn with(mut event: Value, fields: Value) -> Value {
    for (key, value) in fields.as_object().unwrap() {
        event[key] = value.clone();
    }
    event
}

/// A signed-in client with the account `account_id(1)` and `SEAT` listed.
async fn reporting() -> (FakeAccountServer, Client) {
    let (server, client, _) = signed_in().await;
    client
        .post("/v1/accounts", json!({"id": account_id(1), "name": "Work"}))
        .await
        .ok::<Value>();
    server.set_monitored_mailboxes(&[SEAT]);
    (server, client)
}

async fn report(client: &Client, body: Value) -> Answer {
    client.post("/v1/monitoring/events", body).await
}

#[tokio::test]
async fn lists_seats_as_salted_hashes_only() {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&["Seat@Example.com"]);
    server.set_monitoring_refresh(42);
    let list: Value = client.get("/v1/monitoring").await.ok();
    let salt = server.monitoring_salt();
    assert_eq!(list["salt"], salt);
    assert_eq!(list["refreshSeconds"], 42);
    assert_eq!(
        list["hashes"],
        json!([server.monitoring_hash("seat@example.com")])
    );
    assert!(!list.to_string().contains("example.com"));
    // Computed independently of the daemon's own code.
    assert_eq!(
        server.monitoring_hash(" SEAT@example.com "),
        crate::monitoring::seat_hash_for_tests(&salt, "seat@example.com")
    );
    Client::new(&server)
        .get("/v1/monitoring")
        .await
        .fails(401, "unauthorized");
}

#[tokio::test]
async fn restricts_copies_of_every_listed_mailbox_unless_the_caller_may_copy_them() {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_unmonitored_mailboxes(&["Quiet@Example.com"]);
    let list: Value = client.get("/v1/monitoring").await.ok();
    assert_eq!(list["hashes"], json!([server.monitoring_hash(SEAT)]));
    assert_eq!(
        list["restricted"],
        json!([
            server.monitoring_hash(SEAT),
            server.monitoring_hash("quiet@example.com")
        ]),
        "monitored or not"
    );

    server.set_seat_copy_allowed("zoe@example.com", true);
    let list: Value = client.get("/v1/monitoring").await.ok();
    assert_eq!(list["restricted"], json!([]), "at once, for this user only");
    assert_eq!(list["hashes"], json!([server.monitoring_hash(SEAT)]));

    server.set_seat_copy_allowed("zoe@example.com", false);
    server.set_monitoring_sends_restricted(false);
    let list: Value = client.get("/v1/monitoring").await.ok();
    assert!(list.get("restricted").is_none(), "an older server");
}

#[tokio::test]
async fn takes_reports_for_listed_seats_and_the_callers_accounts() {
    let (server, client) = reporting().await;
    let answer: Value = report(
        &client,
        json!({
            "present": [SEAT],
            "events": [
                event("vm.started", " Seat@Example.com", &account_id(1)),
                event("vm.started", "other@example.com", &account_id(1)),
                event("vm.started", SEAT, &account_id(9)),
                event("vm.started", "not an address", &account_id(1)),
            ],
        }),
    )
    .await
    .ok();
    assert_eq!(answer, json!({"accepted": 1, "dropped": 3}));
    let reports = server.monitoring_reports();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].present, [SEAT]);
    assert_eq!(reports[0].types(), ["vm.started"; 4]);
    assert_eq!(reports[0].stored, 1);
    assert!(
        reports[0].body.contains("other@example.com"),
        "bodies are kept"
    );
    let empty: Value = report(&client, json!({})).await.ok();
    assert_eq!(
        empty,
        json!({"accepted": 0, "dropped": 0}),
        "both may be left out"
    );
}

#[tokio::test]
async fn drops_an_event_that_breaks_a_rule_alone() {
    let (server, client) = reporting().await;
    let account = account_id(1);
    let base = |kind: &str| event(kind, SEAT, &account);
    let session = |kind: &str| with(base(kind), json!({"session": "s-1"}));
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(8 * 24))
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let ahead = (jiff::Timestamp::now() + jiff::SignedDuration::from_mins(10))
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let in_taipei = jiff::Timestamp::now()
        .display_with_offset(jiff::tz::offset(8))
        .to_string();
    let taken = [
        base("vm.started"),
        with(
            session("session.working"),
            json!({"activity": "editing", "project": "my-app"}),
        ),
        with(session("session.waiting"), json!({"reason": "question"})),
        // A folder name the server can't keep is stored as null.
        with(session("session.started"), json!({"project": "a/b"})),
        with(base("reporting.interrupted"), json!({"project": "my-app"})),
        with(base("vm.stopped"), json!({"project": ".."})),
        with(base("vm.failed"), json!({"device": null})),
        with(base("reporting.resumed"), json!({"occurredAt": in_taipei})),
        with(
            session("session.refused"),
            json!({"category": "cyber", "project": "my-app"}),
        ),
        with(session("session.refused"), json!({"category": null})),
        with(session("session.refused"), json!({"category": "a.b_c-9"})),
        session("session.refused"),
        with(
            session("session.refusal_suspected"),
            json!({"project": "my-app"}),
        ),
    ];
    let mut no_device = base("claude.signed_out");
    no_device.as_object_mut().unwrap().remove("device");
    let dropped = [
        base("vm.rebooted"),
        base("client.online"),
        session("session.working"),
        with(session("session.idle"), json!({"activity": "editing"})),
        with(base("vm.started"), json!({"session": "s-1"})),
        with(base("vm.started"), json!({"project": "my-app"})),
        base("session.started"),
        with(session("session.working"), json!({"activity": "sleeping"})),
        with(session("session.waiting"), json!({"reason": "bored"})),
        with(base("session.ended"), json!({"session": "has space"})),
        base("session.refused"),
        base("session.refusal_suspected"),
        with(session("session.refused"), json!({"category": "Cyber"})),
        with(session("session.refused"), json!({"category": " cyber"})),
        with(session("session.refused"), json!({"category": "_cyber"})),
        with(session("session.refused"), json!({"category": ""})),
        with(
            session("session.refused"),
            json!({"category": "c".repeat(65)}),
        ),
        with(session("session.refused"), json!({"activity": "editing"})),
        with(
            session("session.refusal_suspected"),
            json!({"category": "cyber"}),
        ),
        with(session("session.idle"), json!({"category": "cyber"})),
        with(base("session.ended"), json!({"session": "s".repeat(65)})),
        with(base("vm.started"), json!({"occurredAt": "yesterday"})),
        with(base("vm.started"), json!({"occurredAt": old})),
        with(base("vm.started"), json!({"occurredAt": ahead})),
        with(
            base("vm.started"),
            json!({"id": "00000000-0000-0000-0000-000000000000"}),
        ),
        with(base("vm.started"), json!({"id": "not-a-uuid"})),
        with(base("vm.started"), json!({"account": "work"})),
        with(base("vm.started"), json!({"device": "this-mac"})),
        with(
            base("vm.started"),
            json!({"email": format!("{}@example.com", "a".repeat(320))}),
        ),
    ];
    let mut events: Vec<Value> = taken.to_vec();
    events.push(no_device);
    events.extend(dropped.iter().cloned());
    let answer: Value = report(&client, json!({"present": [], "events": events}))
        .await
        .ok();
    assert_eq!(
        answer,
        json!({"accepted": taken.len() + 1, "dropped": dropped.len()})
    );
    assert_eq!(server.monitoring_reports().len(), 1);
}

#[tokio::test]
async fn refuses_a_request_that_is_not_the_expected_shape() {
    let (server, client) = reporting().await;
    let good = || event("vm.started", SEAT, &account_id(1));
    let refused = [
        json!({"present": [], "events": [good()], "extra": true}),
        json!({"present": [], "events": [with(good(), json!({"prompt": "never"}))]}),
        json!({"present": [], "events": [with(good(), json!({"id": 7}))]}),
        json!({"present": [], "events": [with(good(), json!({"session": 7}))]}),
        json!({"present": [], "events": [with(good(), json!({"explanation": "never"}))]}),
        json!({"present": [], "events": [with(good(), json!({"category": 7}))]}),
        json!({"present": "everyone", "events": []}),
        json!({"present": [], "events": vec![good(); 201]}),
        json!({"present": vec![SEAT; 201], "events": []}),
        json!({"present": [format!("{}@example.com", "a".repeat(320))], "events": []}),
    ];
    for body in refused {
        report(&client, body).await.fails(400, "invalid_request");
    }
    let body = json!({"present": [SEAT], "events": [good()]});
    for device in [
        None,
        Some("6f1c1c0e-6d5e-4b8f-9d61-0d8f3c1e2a11"),
        Some("this-mac"),
    ] {
        let other = Client {
            device,
            ..client.clone()
        };
        report(&other, body.clone())
            .await
            .fails(400, "invalid_request");
    }
    let large: Vec<Value> = (0..190)
        .map(|_| with(good(), json!({"project": "p".repeat(128), "session": null})))
        .map(|event| {
            with(
                event,
                json!({"email": format!("{}@example.com", "a".repeat(300))}),
            )
        })
        .collect();
    report(&client, json!({"present": [], "events": large}))
        .await
        .fails(413, "invalid_request");
    assert!(server.monitoring_reports().is_empty(), "nothing was taken");
}

#[tokio::test]
async fn a_repeated_event_is_accepted_again_but_stored_once() {
    let (server, client) = reporting().await;
    let event = event("vm.started", SEAT, &account_id(1));
    let answer: Value = report(&client, json!({"events": [event.clone(), event.clone()]}))
        .await
        .ok();
    assert_eq!(answer, json!({"accepted": 2, "dropped": 0}));
    let again: Value = report(&client, json!({"events": [event]})).await.ok();
    assert_eq!(again, json!({"accepted": 1, "dropped": 0}));
    let stored: Vec<usize> = server
        .monitoring_reports()
        .iter()
        .map(|report| report.stored)
        .collect();
    assert_eq!(stored, [1, 0]);
}

fn reading(email: &str, account: &str) -> Value {
    json!({
        "id": uuid::Uuid::new_v4().to_string(),
        "email": email,
        "account": account,
        "device": DEVICE,
        "session": "s-1",
        "at": now_text(),
        "limits": [
            {"kind": "five_hour", "percentUsed": 42, "resetsAt": "2026-11-15T10:00:00Z"},
            {"kind": "seven_day", "percentUsed": 7.5, "resetsAt": null},
        ],
        "requests": 1,
        "costUsd": 0.37,
    })
}

#[tokio::test]
async fn takes_usage_readings_by_the_rules_events_follow() {
    let (server, client) = reporting().await;
    let account = account_id(1);
    let base = || reading(SEAT, &account);
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(8 * 24))
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let taken = [
        base(),
        with(
            base(),
            json!({"costUsd": null, "requests": 0, "limits": []}),
        ),
        with(base(), json!({"device": null})),
        with(base(), json!({"email": " Seat@Example.com"})),
    ];
    let limit = |fields: Value| {
        let mut one = json!({"kind": "five_hour", "percentUsed": 1, "resetsAt": null});
        for (key, value) in fields.as_object().unwrap() {
            one[key] = value.clone();
        }
        with(base(), json!({"limits": [one]}))
    };
    let dropped = [
        with(base(), json!({"email": "other@example.com"})),
        with(base(), json!({"account": account_id(9)})),
        with(base(), json!({"id": "not-a-uuid"})),
        with(base(), json!({"at": old})),
        with(base(), json!({"at": "yesterday"})),
        with(base(), json!({"session": "has space"})),
        with(base(), json!({"costUsd": -1})),
        with(base(), json!({"requests": 1_001})),
        with(
            base(),
            json!({"limits": vec![json!({"kind": "k", "percentUsed": 1}); 9]}),
        ),
        limit(json!({"kind": ""})),
        limit(json!({"kind": "k".repeat(65)})),
        limit(json!({"percentUsed": -1})),
        limit(json!({"resetsAt": "soon"})),
    ];
    let mut usage: Vec<Value> = taken.to_vec();
    usage.extend(dropped.iter().cloned());
    let answer: Value = report(&client, json!({"present": [SEAT], "usage": usage}))
        .await
        .ok();
    assert_eq!(
        answer,
        json!({
            "accepted": 0,
            "dropped": 0,
            "usage": {"accepted": taken.len(), "dropped": dropped.len()},
        })
    );
    let reports = server.monitoring_reports();
    assert_eq!(reports[0].usage.len(), taken.len() + dropped.len());
    assert_eq!(reports[0].usage_stored, taken.len());

    let again: Value = report(&client, json!({"usage": [taken[0].clone()]}))
        .await
        .ok();
    assert_eq!(again["usage"]["accepted"], 1, "a repeated id is accepted");
    let empty: Value = report(&client, json!({"usage": []})).await.ok();
    assert_eq!(
        empty,
        json!({"accepted": 0, "dropped": 0, "usage": {"accepted": 0, "dropped": 0}})
    );
    assert_eq!(
        server.monitoring_reports()[1].usage_stored,
        0,
        "not stored twice"
    );

    for refused in [
        json!({"usage": vec![with(base(), json!({"limits": []})); 201]}),
        json!({"usage": [with(base(), json!({"prompt": "never"}))]}),
        json!({"usage": [with(base(), json!({"requests": "one"}))]}),
        json!({"usage": [with(base(), json!({"limits": [{"kind": "k", "percentUsed": 1, "tokens": 9}]}))]}),
    ] {
        report(&client, refused).await.fails(400, "invalid_request");
    }
    assert_eq!(server.monitoring_reports().len(), 3);
}

#[tokio::test]
async fn as_a_server_from_before_usage_it_refuses_any_report_with_readings() {
    let (server, client) = reporting().await;
    server.set_monitoring_takes_usage(false);
    let event = event("vm.started", SEAT, &account_id(1));
    for usage in [json!([reading(SEAT, &account_id(1))]), json!([])] {
        report(
            &client,
            json!({"present": [SEAT], "events": [event.clone()], "usage": usage}),
        )
        .await
        .fails(400, "invalid_request");
    }
    let answer: Value = report(&client, json!({"present": [SEAT], "events": [event]}))
        .await
        .ok();
    assert_eq!(answer["accepted"], 1, "the events alone are taken");
    assert_eq!(server.monitoring_reports().len(), 1);
}
