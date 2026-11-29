use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::auth::fake::FakeMailboxProxy;

const SEAT: &str = "seat@example.com";
const EVENTS: &str = "/v1/monitoring/events";
const APPLIED: &str = "/v1/monitoring/proxy-applied";
const LINK: &str = "vless://b831381d-6324-4d53-ad4f-8cda48b30811@node.example.com:443\
                    ?encryption=none&security=tls&type=ws#Company";

/// A signed-in client reporting `SEAT`, offered proxies whatever its version.
async fn reporting() -> (FakeAccountServer, Client) {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_mailbox_proxy_floor("0.1.0");
    (server, client)
}

async fn present(client: &Client) -> Value {
    client
        .post(EVENTS, json!({"present": [SEAT]}))
        .await
        .ok::<Value>()
}

#[tokio::test]
async fn offers_a_mailbox_proxy_until_the_app_acknowledges_it() {
    let (server, client) = reporting().await;
    assert_eq!(present(&client).await["proxies"], json!([]));
    server.set_mailbox_proxy(SEAT, "203.0.113.9", 1080, Some(("user", "pass")));
    let answer = present(&client).await;
    assert_eq!(
        answer["proxies"],
        json!([{
            "email": SEAT,
            "revision": 1,
            "proxy": {"host": "203.0.113.9", "port": 1080, "username": "user", "password": "pass"},
            "proxyLink": null,
        }])
    );
    assert_eq!(
        (answer["accepted"].clone(), answer["dropped"].clone()),
        (json!(0), json!(0))
    );
    // Offered again until acknowledged.
    assert_eq!(
        present(&client).await["proxies"].as_array().unwrap().len(),
        1
    );
    let done: Value = client
        .post(APPLIED, json!({"email": SEAT, "revision": 1}))
        .await
        .ok();
    assert_eq!(done, json!({}));
    assert_eq!(present(&client).await["proxies"], json!([]));

    server.set_mailbox_proxy_link(SEAT, LINK);
    let answer = present(&client).await;
    assert_eq!(answer["proxies"][0]["revision"], 2);
    assert_eq!(answer["proxies"][0]["proxy"], Value::Null);
    assert_eq!(answer["proxies"][0]["proxyLink"], LINK);
    // An older revision acknowledged again changes nothing.
    client
        .post(APPLIED, json!({"email": SEAT, "revision": 1}))
        .await
        .ok::<Value>();
    assert_eq!(present(&client).await["proxies"][0]["revision"], 2);
    assert_eq!(
        server.mailbox_proxy(SEAT).unwrap(),
        FakeMailboxProxy {
            revision: 2,
            applied: 1
        }
    );
    // Only seats the request lists.
    let silent: Value = client.post(EVENTS, json!({})).await.ok();
    assert_eq!(silent["proxies"], json!([]));
    // Taken off the list, the mailbox offers nothing and takes no acknowledgment.
    server.set_monitored_mailboxes(&[]);
    assert_eq!(present(&client).await["proxies"], json!([]));
    client
        .post(APPLIED, json!({"email": SEAT, "revision": 2}))
        .await
        .fails(404, "not_found");
}

#[tokio::test]
async fn offers_come_sorted_by_address() {
    let (server, client) = reporting().await;
    server.set_monitored_mailboxes(&["b@example.com", "A@example.com"]);
    server.set_mailbox_proxy("b@example.com", "203.0.113.9", 1080, None);
    server.set_mailbox_proxy("a@example.com", "203.0.113.10", 1080, None);
    let answer: Value = client
        .post(
            EVENTS,
            json!({"present": ["b@example.com", " A@Example.com"]}),
        )
        .await
        .ok();
    let emails: Vec<&str> = answer["proxies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["email"].as_str().unwrap())
        .collect();
    assert_eq!(emails, ["a@example.com", "b@example.com"]);
}

#[tokio::test]
async fn older_apps_get_the_answer_they_know() {
    let (server, client, _) = signed_in().await;
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_mailbox_proxy(SEAT, "203.0.113.9", 1080, None);
    // The test client says it is 0.1.0, below the server's floor.
    assert_eq!(present(&client).await, json!({"accepted": 0, "dropped": 0}));
}

#[tokio::test]
async fn a_mailbox_belongs_to_the_first_user_that_reports_it() {
    let (server, client) = reporting().await;
    server.set_mailbox_proxy(SEAT, "203.0.113.9", 1080, None);
    assert_eq!(
        present(&client).await["proxies"].as_array().unwrap().len(),
        1
    );
    server.create_user("other@example.com");
    let other = Client::new(&server);
    let auth = log_in(&server, &other, "other@example.com").await;
    let other = other.signed_in(&auth);
    assert_eq!(present(&other).await["proxies"], json!([]));
    other
        .post(APPLIED, json!({"email": SEAT, "revision": 1}))
        .await
        .fails(404, "not_found");
    assert_eq!(server.mailbox_proxy(SEAT).unwrap().applied, 0);
}

#[tokio::test]
async fn acknowledgments_are_checked() {
    let (server, client) = reporting().await;
    server.set_mailbox_proxy(SEAT, "203.0.113.9", 1080, None);
    present(&client).await;
    for (body, field) in [
        (json!({"email": SEAT, "revision": "1"}), Some("revision")),
        (json!({"email": SEAT, "revision": -1}), Some("revision")),
        (json!({"email": SEAT, "revision": 2}), Some("revision")),
        (json!({"email": 7, "revision": 1}), Some("email")),
        (json!({"email": SEAT}), None),
        (json!({"email": SEAT, "revision": 1, "extra": true}), None),
    ] {
        let answer = client.post(APPLIED, body.clone()).await;
        answer.fails(400, "invalid_request");
        if let Some(field) = field {
            assert_eq!(answer.params()["field"], field, "{body}");
        }
    }
    client
        .post(
            APPLIED,
            json!({"email": "unlisted@example.com", "revision": 1}),
        )
        .await
        .fails(404, "not_found");
    assert!(server.mailbox_acknowledgments().is_empty());
}
