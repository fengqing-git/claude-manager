use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::auth::wire::{AccountCreated, AccountRenamed};

async fn add(client: &Client, index: u8) -> Answer {
    client
        .post(
            "/v1/accounts",
            json!({"id": account_id(index), "name": format!("Claude {index}")}),
        )
        .await
}

#[tokio::test]
async fn accounts_register_rename_and_go_without_a_limit() {
    let (server, client, _) = signed_in().await;
    let first: AccountCreated = add(&client, 1).await.ok();
    assert_eq!(first.account.id, account_id(1));
    let again: AccountCreated = add(&client, 1).await.ok();
    assert_eq!(again.account, first.account);
    for index in 2..=12 {
        add(&client, index).await.ok::<AccountCreated>();
    }

    let renamed: AccountRenamed = client
        .patch(
            &format!("/v1/accounts/{}", account_id(1)),
            json!({"name": " Work "}),
        )
        .await
        .ok();
    assert_eq!(renamed.account.name, "Work");
    client
        .patch(
            &format!("/v1/accounts/{}", account_id(99)),
            json!({"name": "x"}),
        )
        .await
        .fails(404, "account_unknown");
    let listed: Value = client.get("/v1/accounts").await.ok();
    assert_eq!(listed["accounts"][0]["name"], "Work");
    assert!(listed["accounts"][1]["createdAt"].is_string());
    assert_eq!(listed["accounts"].as_array().unwrap().len(), 12);

    client
        .delete(&format!("/v1/accounts/{}", account_id(2)))
        .await
        .ok::<Value>();
    client
        .delete(&format!("/v1/accounts/{}", account_id(2)))
        .await
        .fails(404, "account_unknown");
    assert_eq!(server.accounts("zoe@example.com").len(), 11);
    assert_eq!(
        server.accounts("zoe@example.com")[0],
        (account_id(1), "Work".to_owned())
    );

    let anonymous = Client {
        device: None,
        ..client.clone()
    };
    add(&anonymous, 40).await.fails(400, "invalid_request");
    client
        .post("/v1/accounts", json!({"id": "not-a-uuid", "name": "x"}))
        .await
        .fails(400, "invalid_request");
}

#[tokio::test]
async fn another_persons_account_id_is_refused() {
    let (server, client, _) = signed_in().await;
    add(&client, 1).await.ok::<AccountCreated>();
    server.create_user("other@example.com");
    let other = log_in(&server, &Client::new(&server), "other@example.com").await;
    let other = Client::new(&server).signed_in(&other);
    add(&other, 1).await.fails(409, "invalid_request");
    assert!(server.accounts("other@example.com").is_empty());
}

/// The profile still carries the subscription fields earlier versions of the app read.
#[tokio::test]
async fn the_profile_keeps_the_fields_earlier_versions_read() {
    let (_server, client, _) = signed_in().await;
    add(&client, 1).await.ok::<AccountCreated>();
    let me: Value = client.get("/v1/me").await.ok();
    assert_eq!(me["plan"], Value::Null);
    assert_eq!(me["expiresAt"], "2100-01-01T00:00:00Z");
    assert_eq!(me["accounts"]["used"], 1);
    let me: crate::auth::wire::Me = serde_json::from_value(me).unwrap();
    assert_eq!(me.email, "zoe@example.com");
}

#[tokio::test]
async fn passes_and_gift_cards_are_gone() {
    let (_server, client, _) = signed_in().await;
    for (path, body) in [
        ("/v1/ticket", json!({"accountIds": []})),
        ("/v1/redeem", json!({"cardKeys": ["X"]})),
    ] {
        client.post(path, body).await.fails(404, "not_found");
    }
    for path in ["/v1/plans", "/v1/redemptions"] {
        client.get(path).await.fails(404, "not_found");
    }
}
