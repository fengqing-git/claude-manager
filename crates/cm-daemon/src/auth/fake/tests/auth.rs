use jiff::SignedDuration;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::*;
use crate::auth::wire::{Me, UserStatus};

#[tokio::test]
async fn registers_with_a_code_alone() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    let email = "New.Person@Example.com";
    assert_eq!(send_code(&client, email, "register").await.status, 204);
    let code = server.code_for("new.person@example.com").unwrap();
    assert!(code.len() == 6 && code.bytes().all(|byte| byte.is_ascii_digit()));
    let register = |code: &str| json!({"email": email, "code": code, "device": device()});

    let wrong = if code == "000000" { "111111" } else { "000000" };
    client
        .post("/v1/auth/register", register(wrong))
        .await
        .fails(400, "email_code_invalid");
    assert!(server.accounts(email).is_empty());

    let auth: AuthResult = client.post("/v1/auth/register", register(&code)).await.ok();
    assert_eq!(auth.me.email, "new.person@example.com");
    assert_eq!(auth.me.username, "new.person");
    assert_eq!(auth.me.status, UserStatus::Active);
    assert!(auth.access_expires_at > server.now());
    assert_ne!(auth.access_token, auth.refresh_token);

    let me: Me = client.signed_in(&auth).get("/v1/me").await.ok();
    assert_eq!(me.id, auth.me.id);

    send_code(&client, email, "register")
        .await
        .fails(409, "email_taken");
}

#[tokio::test]
async fn login_needs_a_registered_email_and_the_right_code() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    send_code(&client, "zoe@example.com", "login")
        .await
        .fails(404, "email_not_registered");
    server.create_user("zoe@example.com");
    assert_eq!(
        send_code(&client, "zoe@example.com", "login").await.status,
        204
    );
    let code = server.code_for("zoe@example.com").unwrap();
    let login = |code: &str| json!({"email": "zoe@example.com", "code": code, "device": device()});
    let wrong = if code == "000000" { "111111" } else { "000000" };
    for _ in 0..5 {
        client
            .post("/v1/auth/login", login(wrong))
            .await
            .fails(400, "email_code_invalid");
    }
    client
        .post("/v1/auth/login", login(&code))
        .await
        .fails(410, "email_code_expired");

    let auth = log_in(&server, &client, "zoe@example.com").await;
    assert_eq!(auth.me.email, "zoe@example.com");
    assert_eq!(server.code_for("zoe@example.com"), None);
}

#[tokio::test]
async fn codes_expire_after_ten_minutes() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    server.create_user("zoe@example.com");
    send_code(&client, "zoe@example.com", "login").await;
    let code = server.code_for("zoe@example.com").unwrap();
    server.advance(SignedDuration::from_mins(11));
    client
        .post(
            "/v1/auth/login",
            json!({"email": "zoe@example.com", "code": code, "device": device()}),
        )
        .await
        .fails(410, "email_code_expired");
}

#[tokio::test]
async fn codes_need_a_passing_turnstile_token() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    let request = |token: &str| json!({"email": "zoe@example.com", "purpose": "register", "turnstileToken": token});
    client
        .post("/v1/auth/code", request(""))
        .await
        .fails(403, "turnstile_failed");
    server.reject_turnstile(true);
    client
        .post("/v1/auth/code", request(TURNSTILE_TOKEN))
        .await
        .fails(403, "turnstile_failed");
    assert_eq!(server.code_for("zoe@example.com"), None);
    server.reject_turnstile(false);
    assert_eq!(client.post("/v1/auth/code", request("x")).await.status, 204);
    client
        .post(
            "/v1/auth/code",
            json!({"email": "not an email", "purpose": "login", "turnstileToken": "x"}),
        )
        .await
        .fails(400, "invalid_request");
}

#[tokio::test]
async fn refreshing_rotates_and_reusing_an_old_token_revokes_the_session() {
    let (server, client, first) = signed_in().await;
    let refresh = |token: &str| json!({"refreshToken": token, "device": device()});
    let second: AuthResult = client
        .post("/v1/auth/refresh", refresh(&first.refresh_token))
        .await
        .ok();
    assert_ne!(second.refresh_token, first.refresh_token);
    assert_ne!(second.access_token, first.access_token);
    let me: Me = client.signed_in(&second).get("/v1/me").await.ok();
    assert_eq!(me.id, first.me.id);

    // Its own device may bring back a token whose answer it lost, for five minutes: the
    // session rotates again, and the token never received retires as well.
    server.advance(SignedDuration::from_mins(4));
    let third: AuthResult = client
        .post("/v1/auth/refresh", refresh(&first.refresh_token))
        .await
        .ok();
    assert_ne!(third.refresh_token, second.refresh_token);
    server.advance(SignedDuration::from_mins(2));
    let late = client
        .post("/v1/auth/refresh", refresh(&first.refresh_token))
        .await;
    late.fails(401, "session_revoked");
    assert_eq!(late.params()["reason"], "refresh_reuse");
    client
        .post("/v1/auth/refresh", refresh(&third.refresh_token))
        .await
        .fails(401, "session_revoked");
    client
        .signed_in(&third)
        .get("/v1/me")
        .await
        .fails(401, "unauthorized");
    client
        .post("/v1/auth/refresh", refresh("cmr_unknown"))
        .await
        .fails(401, "unauthorized");
}

#[tokio::test]
async fn only_the_sessions_own_device_may_bring_back_an_old_token() {
    let (_server, client, first) = signed_in().await;
    let second: AuthResult = client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": first.refresh_token, "device": device()}),
        )
        .await
        .ok();
    let mut elsewhere = device();
    elsewhere["id"] = json!("0b6c1f2e-5d7a-4c1e-9b8a-2f4d6e8a1c3b");
    client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": first.refresh_token, "device": elsewhere}),
        )
        .await
        .fails(401, "session_revoked");
    client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": second.refresh_token, "device": device()}),
        )
        .await
        .fails(401, "session_revoked");
}

#[tokio::test]
async fn access_tokens_expire_and_refresh_tokens_renew_them() {
    let (server, client, auth) = signed_in().await;
    server.advance(SignedDuration::from_mins(16));
    client.get("/v1/me").await.fails(401, "unauthorized");
    let renewed: AuthResult = client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": auth.refresh_token, "device": device()}),
        )
        .await
        .ok();
    assert!(
        client
            .signed_in(&renewed)
            .get("/v1/me")
            .await
            .status
            .is_success()
    );

    server.set_access_ttl(SignedDuration::from_secs(30));
    let short = log_in(&server, &client, "zoe@example.com").await;
    let lifetime = short.access_expires_at.duration_since(server.now());
    assert!(lifetime <= SignedDuration::from_secs(30), "{lifetime:?}");
}

#[tokio::test]
async fn logging_out_ends_the_session() {
    let (server, client, auth) = signed_in().await;
    let other = log_in(&server, &client, "zoe@example.com").await;
    assert_eq!(
        client.post("/v1/auth/logout", Value::Null).await.status,
        204
    );
    client.get("/v1/me").await.fails(401, "unauthorized");
    client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": auth.refresh_token, "device": device()}),
        )
        .await
        .fails(401, "session_revoked");
    assert!(
        client
            .signed_in(&other)
            .get("/v1/me")
            .await
            .status
            .is_success()
    );

    server.revoke_sessions("zoe@example.com");
    client
        .signed_in(&other)
        .get("/v1/me")
        .await
        .fails(401, "unauthorized");
    let revoked = client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": other.refresh_token, "device": device()}),
        )
        .await;
    revoked.fails(401, "session_revoked");
    assert_eq!(revoked.params()["reason"], "admin");
}

#[tokio::test]
async fn banned_users_are_refused_everywhere() {
    let (server, client, auth) = signed_in().await;
    server.ban("zoe@example.com");
    client.get("/v1/me").await.fails(403, "user_banned");
    client
        .post(
            "/v1/auth/refresh",
            json!({"refreshToken": auth.refresh_token, "device": device()}),
        )
        .await
        .fails(403, "user_banned");
    send_code(&client, "zoe@example.com", "login")
        .await
        .fails(403, "user_banned");
}

#[tokio::test]
async fn protected_paths_need_a_bearer_and_public_ones_do_not() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    for path in [
        "/v1/me",
        "/v1/accounts",
        "/v1/components?platform=macos-arm64",
    ] {
        client.get(path).await.fails(401, "unauthorized");
    }
    client
        .post("/v1/accounts", json!({"id": account_id(1), "name": "x"}))
        .await
        .fails(401, "unauthorized");
    let announcements: Vec<Value> = client.get("/v1/announcements").await.ok();
    assert!(announcements.is_empty());
}

#[tokio::test]
async fn malformed_requests_are_refused() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    let broken = client
        .try_send(
            reqwest::Method::POST,
            "/v1/auth/code",
            Some(("application/json", b"{".to_vec())),
        )
        .await
        .unwrap();
    broken.fails(400, "invalid_request");
    client
        .post("/v1/auth/login", json!({"email": "zoe@example.com"}))
        .await
        .fails(400, "invalid_request");
    let huge = vec![b' '; 65 * 1024];
    client
        .try_send(
            reqwest::Method::POST,
            "/v1/auth/code",
            Some(("application/json", huge)),
        )
        .await
        .unwrap()
        .fails(413, "invalid_request");
    client.get("/v1/nothing").await.fails(404, "not_found");
    client
        .delete("/v1/announcements")
        .await
        .fails(405, "invalid_request");
}
