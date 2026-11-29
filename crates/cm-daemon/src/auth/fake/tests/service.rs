use cm_proto::{Announcement, AnnouncementLevel};
use jiff::SignedDuration;
use pretty_assertions::assert_eq;
use reqwest::Method;
use serde_json::json;

use super::*;
use crate::auth::fake::FakeComponent;
use crate::auth::signed::{ManifestPayload, Signed};
use crate::auth::wire::Me;

#[tokio::test]
async fn component_manifests_are_signed_per_platform() {
    let (server, client, _) = signed_in().await;
    let component = FakeComponent {
        id: "linux-base".into(),
        kind: "linux-image".into(),
        version: "20261001-1".into(),
        url: "https://example.com/linux.tar.xz".into(),
        sha512: Some("ab".repeat(64)),
        size: 1234,
        extra: [("arch".to_owned(), json!("arm64"))].into(),
        ..FakeComponent::default()
    };
    server.set_components("macos-arm64", vec![component]);
    let signed: Signed = client.get("/v1/components?platform=macos-arm64").await.ok();
    let manifest = signed
        .open::<ManifestPayload>(server.config().keys())
        .unwrap();
    assert_eq!(manifest.platform, "macos-arm64");
    assert_eq!(manifest.components.len(), 1);
    assert_eq!(manifest.components[0].id, "linux-base");
    assert_eq!(manifest.components[0].size, 1234);
    assert_eq!(manifest.components[0].extra["arch"], "arm64");

    assert_eq!(manifest.components[0].kind, "linux-image");
    client
        .get("/v1/components?platform=windows-x64")
        .await
        .fails(404, "not_found");
    client
        .get("/v1/components?platform=linux-x64")
        .await
        .fails(400, "invalid_request");
    client
        .get("/v1/components")
        .await
        .fails(400, "invalid_request");
}

#[tokio::test]
async fn an_unreachable_server_closes_connections_without_answering() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    assert_eq!(client.get("/healthz").await.status, 200);
    server.set_unreachable(true);
    let pooled = client.try_send(Method::GET, "/healthz", None).await;
    assert!(pooled.is_err(), "answered while unreachable");
    let fresh = Client::new(&server)
        .try_send(Method::GET, "/v1/announcements", None)
        .await;
    assert!(fresh.is_err(), "answered while unreachable");
    assert!(
        server
            .requests()
            .iter()
            .all(|request| request.path == "/healthz")
    );
    server.set_unreachable(false);
    assert_eq!(client.get("/v1/announcements").await.status, 200);
}

#[tokio::test]
async fn injected_failures_hit_the_next_request_to_that_path_once() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    server.fail_next("/v1/announcements", "internal");
    server.fail_next("/v1/announcements", "rate_limited");
    client.get("/v1/announcements").await.fails(500, "internal");
    let limited = client.get("/v1/announcements").await;
    limited.fails(429, "rate_limited");
    assert_eq!(limited.params()["retryAfter"], "60");
    assert_eq!(client.get("/healthz").await.status, 200);
    assert_eq!(client.get("/v1/announcements").await.status, 200);

    server.fail_next("/v1/auth/code", "email_taken");
    send_code(&client, "zoe@example.com", "register")
        .await
        .fails(409, "email_taken");
}

#[tokio::test]
async fn requests_are_recorded_without_secrets() {
    let (server, client, auth) = signed_in().await;
    client.get("/v1/components?platform=macos-arm64").await;
    let requests = server.requests();
    let paths: Vec<_> = requests
        .iter()
        .map(|request| {
            (
                request.method.as_str(),
                request.path.as_str(),
                request.authorized,
            )
        })
        .collect();
    assert_eq!(
        paths,
        [
            ("POST", "/v1/auth/code", false),
            ("POST", "/v1/auth/login", false),
            ("GET", "/v1/components", true),
        ]
    );
    let last = &requests[2];
    assert_eq!(last.device.as_deref(), Some(DEVICE));
    assert_eq!(last.platform.as_deref(), Some("macos"));
    assert_eq!(last.language.as_deref(), Some("en"));
    let recorded = format!("{requests:?}");
    assert!(!recorded.contains(&auth.access_token));
    assert!(!recorded.contains(&auth.refresh_token));
}

#[tokio::test]
async fn usernames_are_trimmed_and_bounded() {
    let (_server, client, _) = signed_in().await;
    let me: Me = client
        .patch("/v1/me", json!({"username": "  Zoe  "}))
        .await
        .ok();
    assert_eq!(me.username, "Zoe");
    let longest = "字".repeat(32);
    let me: Me = client
        .patch("/v1/me", json!({"username": longest}))
        .await
        .ok();
    assert_eq!(me.username, longest);
    for bad in ["   ", &"a".repeat(33), "tab\there"] {
        client
            .patch("/v1/me", json!({"username": bad}))
            .await
            .fails(400, "invalid_request");
    }
}

#[tokio::test]
async fn avatars_are_kept_as_given_for_their_owner() {
    let (server, client, _) = signed_in().await;
    let png = b"\x89PNG\r\n\x1a\nnot really".to_vec();
    let put = |content_type: &'static str, bytes: Vec<u8>| {
        let client = client.clone();
        async move {
            client
                .try_send(Method::PUT, "/v1/me/avatar", Some((content_type, bytes)))
                .await
                .unwrap()
        }
    };
    let me: Me = put("image/png", png.clone()).await.ok();
    let avatar = me.avatar_id.unwrap();
    let picture = client.get(&format!("/v1/avatars/{avatar}")).await;
    assert_eq!(picture.status, 200);
    assert_eq!(picture.body, png);
    assert_eq!(picture.headers["content-type"], "image/png");
    assert_eq!(picture.headers["cache-control"], "private, max-age=86400");

    put("image/gif", png.clone())
        .await
        .fails(400, "avatar_invalid");
    put("image/webp", Vec::new())
        .await
        .fails(400, "avatar_invalid");
    put("image/jpeg", vec![0; 5 * 1024 * 1024 + 1])
        .await
        .fails(400, "avatar_invalid");
    put("image/jpeg", vec![0; 6 * 1024 * 1024 + 1])
        .await
        .fails(413, "avatar_invalid");

    let stranger = Client::new(&server);
    server.create_user("other@example.com");
    let other = log_in(&server, &stranger, "other@example.com").await;
    stranger
        .signed_in(&other)
        .get(&format!("/v1/avatars/{avatar}"))
        .await
        .fails(404, "not_found");

    let me: Me = client.delete("/v1/me/avatar").await.ok();
    assert_eq!(me.avatar_id, None);
    client
        .get(&format!("/v1/avatars/{avatar}"))
        .await
        .fails(404, "not_found");
}

#[tokio::test]
async fn announcements_follow_the_fake_clock() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    let now = server.now();
    let announcement = |id: &str, starts, ends| Announcement {
        id: id.into(),
        level: AnnouncementLevel::Info,
        title: id.into(),
        body: String::new(),
        starts_at: starts,
        ends_at: ends,
    };
    server.set_announcements(vec![
        announcement("now", None, Some(now + SignedDuration::from_hours(1))),
        announcement("later", Some(now + SignedDuration::from_hours(2)), None),
    ]);
    let ids = |list: Vec<Announcement>| list.into_iter().map(|item| item.id).collect::<Vec<_>>();
    assert_eq!(ids(client.get("/v1/announcements").await.ok()), ["now"]);
    server.advance(SignedDuration::from_hours(3));
    assert_eq!(ids(client.get("/v1/announcements").await.ok()), ["later"]);
}

#[tokio::test]
async fn the_turnstile_page_and_health_check_answer() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    let health = client.get("/healthz").await;
    assert_eq!(
        (health.status.as_u16(), health.body.as_slice()),
        (200, b"ok".as_slice())
    );
    let page = client
        .get("/turnstile?action=login&origin=tauri://localhost")
        .await;
    assert_eq!(page.status, 200);
    assert!(
        page.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/html")
    );
    let policy = page.headers["content-security-policy"].to_str().unwrap();
    assert!(policy.contains("script-src 'sha256-"), "{policy}");
    assert!(
        String::from_utf8(page.body)
            .unwrap()
            .contains(TURNSTILE_TOKEN)
    );
}

#[tokio::test]
async fn the_server_stops_when_shut_down() {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    assert_eq!(client.get("/healthz").await.status, 200);
    let keys = server.key_list();
    assert!(keys.starts_with(&format!("{} ", server.key_id())));
    assert_eq!(
        crate::auth::SigningKeys::parse(&keys).unwrap().ids(),
        [server.key_id().as_str()]
    );
    server.shutdown().await;
    let fresh = reqwest::Client::builder().no_proxy().build().unwrap();
    assert!(
        fresh
            .get(client.base.join("/healthz").unwrap())
            .send()
            .await
            .is_err()
    );
}
