//! Share pages end to end against the in-process stand-in for the account server: an account's
//! Claude publishes a folder and an inline page with the built-in `cm-pages` tools (called
//! through `cm_daemon::testing`, the files read by the real reader program on this computer in
//! place of Linux), changes, lists, turns off and deletes them; the app does the same with
//! `sharePage.*`, and every change is announced with `sharePage.changed`. What arrives at the
//! server is unpacked and compared. The hub is covered by `src/mcp/pages_tests.rs`.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;

use cm_client::Client;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_proto::{
    ErrorCode, Event, SetSharePageEnabled, SetSharePageExpiry, SharePageStatus, SharePageTarget,
    method,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, create_instance, fast_timing, next_event};
use serde_json::{Value, json};

const MISSING: &str = "7c9e6679-7425-40de-944b-e07fc1f90ae7";

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, bytes).unwrap();
}

/// Calls the tool as `account`'s Claude; `(isError, the JSON it answered)`.
async fn tool(
    daemon: &TestDaemon,
    account: cm_model::InstanceId,
    cwd: &Path,
    name: &str,
    arguments: Value,
) -> (bool, Value) {
    let answer = cm_daemon::testing::share_pages_tool(
        daemon.paths.data_dir(),
        account,
        cwd.to_str().unwrap(),
        name,
        arguments,
    )
    .await
    .expect("the daemon is running");
    let text = answer["content"][0]["text"].as_str().unwrap();
    (
        answer["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

async fn signed_in(server: &FakeAccountServer) -> (TestDaemon, Client, cm_model::InstanceId) {
    server.create_user(EMAIL);
    let daemon = membership::daemon(server, fast_timing()).await;
    let client = daemon.client().await;
    membership::sign_in(&client, server, EMAIL).await;
    let account = create_instance(&client, "Work", None).await.instance.id;
    (daemon, client, account)
}

#[tokio::test]
async fn claude_publishes_changes_and_removes_pages_and_the_app_follows() {
    let server = FakeAccountServer::start().await;
    let (daemon, client, account) = signed_in(&server).await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let work = tempfile::tempdir().unwrap();
    let work = work.path().canonicalize().unwrap();
    let png = b"\x89PNG\r\n\x1a\nnot really pixels";
    write(
        &work,
        "dist/index.html",
        b"<link rel=stylesheet href=css/site.css><img src=img/logo.png>",
    );
    write(&work, "dist/css/site.css", b"body { color: #222 }");
    write(&work, "dist/img/logo.png", png);
    write(&work, "dist/.git/HEAD", b"ref: refs/heads/main");

    let (is_error, published) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": "Quarterly demo", "path": "dist"}),
    )
    .await;
    assert!(!is_error, "{published}");
    let url = published["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://localhost:58081/"), "{url}");
    assert_eq!(published["files"], 3);
    assert!(published["expires_at"].is_null());
    assert!(
        published["message"]
            .as_str()
            .unwrap()
            .contains("it does not expire")
    );
    next_event(&mut events, |event| {
        matches!(event, Event::SharePagesChanged)
    })
    .await;

    let pages = server.share_pages();
    assert_eq!(pages.len(), 1);
    let page = &pages[0];
    assert_eq!(page.title, "Quarterly demo");
    assert_eq!(page.account, Some((account.to_string(), "Work".to_owned())));
    let files: Vec<(&str, &[u8])> = page
        .files
        .iter()
        .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
        .collect();
    assert_eq!(
        files,
        [
            ("css/site.css", b"body { color: #222 }".as_slice()),
            ("img/logo.png", png.as_slice()),
            (
                "index.html",
                b"<link rel=stylesheet href=css/site.css><img src=img/logo.png>".as_slice()
            ),
        ]
    );

    // A whole page given inline, gone by itself in a day.
    let (is_error, inline) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": "Chart", "html": "<h1>Chart</h1>", "expires_in_hours": 24}),
    )
    .await;
    assert!(!is_error, "{inline}");
    assert!(!inline["expires_at"].is_null());
    let inline_id = inline["id"].as_str().unwrap().to_owned();

    // New content, title and expiry under the same link.
    write(&work, "v2/index.html", b"<h1>v2</h1>");
    let (is_error, updated) = tool(
        &daemon,
        account,
        &work,
        "update_page",
        json!({"page": url, "path": "v2", "title": "Quarterly demo v2", "expires_at": "2030-01-01T00:00:00Z"}),
    )
    .await;
    assert!(!is_error, "{updated}");
    assert_eq!(updated["url"], url);
    assert_eq!(updated["title"], "Quarterly demo v2");
    assert_eq!(updated["expires_at"], "2030-01-01T00:00:00Z");
    let page = server
        .share_pages()
        .into_iter()
        .find(|page| url.ends_with(&page.slug))
        .unwrap();
    assert_eq!(
        page.files,
        [("index.html".to_owned(), b"<h1>v2</h1>".to_vec())]
    );
    let (is_error, never) = tool(
        &daemon,
        account,
        &work,
        "update_page",
        json!({"page": page.slug, "never_expires": true}),
    )
    .await;
    assert!(!is_error, "{never}");
    assert!(never["expires_at"].is_null());

    let (is_error, listed) = tool(&daemon, account, &work, "list_pages", json!({})).await;
    assert!(!is_error, "{listed}");
    assert_eq!(listed["pages"].as_array().unwrap().len(), 2);
    assert_eq!(listed["usage"]["pages"], 2);
    assert_eq!(listed["usage"]["quota_bytes"], 50 * 1024 * 1024);

    let (is_error, off) = tool(
        &daemon,
        account,
        &work,
        "set_page_enabled",
        json!({"page": page.id, "enabled": false}),
    )
    .await;
    assert!(!is_error, "{off}");
    assert_eq!(off["status"], "disabled");
    let (is_error, on) = tool(
        &daemon,
        account,
        &work,
        "set_page_enabled",
        json!({"page": url, "enabled": true}),
    )
    .await;
    assert!(!is_error, "{on}");
    assert_eq!(on["status"], "active");

    // The app sees the same pages, newest change first, and manages them too.
    let app = client.call::<method::SharePageList>(()).await.unwrap();
    assert_eq!(app.pages.len(), 2);
    assert_eq!(app.pages[0].id, page.id);
    assert_eq!(app.pages[0].account.as_deref(), Some("Work"));
    assert_eq!(app.usage.pages, 2);
    assert_eq!(app.usage.max_pages, 100);
    let turned_off = client
        .call::<method::SharePageSetEnabled>(SetSharePageEnabled {
            id: inline_id.clone(),
            enabled: false,
        })
        .await
        .unwrap();
    assert_eq!(turned_off.status, SharePageStatus::Disabled);
    next_event(&mut events, |event| {
        matches!(event, Event::SharePagesChanged)
    })
    .await;
    let at: jiff::Timestamp = "2029-06-01T00:00:00Z".parse().unwrap();
    let expiring = client
        .call::<method::SharePageSetExpiry>(SetSharePageExpiry {
            id: inline_id.clone(),
            expires_at: Some(at),
        })
        .await
        .unwrap();
    assert_eq!(expiring.expires_at, Some(at));
    let past = client
        .call::<method::SharePageSetExpiry>(SetSharePageExpiry {
            id: inline_id.clone(),
            expires_at: Some("2020-01-01T00:00:00Z".parse().unwrap()),
        })
        .await
        .unwrap_err();
    assert_eq!(past.code, ErrorCode::InvalidRequest);
    assert_eq!(past.param("field"), Some("expiresAt"));
    let missing = client
        .call::<method::SharePageDelete>(SharePageTarget { id: MISSING.into() })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    client
        .call::<method::SharePageDelete>(SharePageTarget { id: inline_id })
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::SharePagesChanged)
    })
    .await;

    // Staff turned the page off: neither Claude nor the app can turn it on.
    server.lock_share_page(&page.id);
    let locked = client
        .call::<method::SharePageSetEnabled>(SetSharePageEnabled {
            id: page.id.clone(),
            enabled: true,
        })
        .await
        .unwrap_err();
    assert_eq!(locked.code, ErrorCode::InvalidRequest);
    assert_eq!(locked.param("reason"), Some("locked"));
    let (is_error, refused) = tool(
        &daemon,
        account,
        &work,
        "set_page_enabled",
        json!({"page": url, "enabled": true}),
    )
    .await;
    assert!(is_error);
    assert!(
        refused["error"].as_str().unwrap().contains("staff"),
        "{refused}"
    );

    let (is_error, deleted) =
        tool(&daemon, account, &work, "delete_page", json!({"page": url})).await;
    assert!(!is_error, "{deleted}");
    assert!(
        deleted["message"]
            .as_str()
            .unwrap()
            .contains("cannot be undone")
    );
    assert!(server.share_pages().is_empty());
    assert_eq!(server.unfinished_page_uploads(), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn refusals_read_as_what_to_do_and_leave_nothing_behind() {
    let server = FakeAccountServer::start().await;
    let (daemon, client, account) = signed_in(&server).await;
    let work = tempfile::tempdir().unwrap();
    let work = work.path().canonicalize().unwrap();
    write(&work, "big/index.html", &vec![b'a'; 3 * 1024 * 1024]);

    server.set_page_quota(EMAIL, 1024 * 1024);
    let (is_error, refused) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": "Big", "path": "big"}),
    )
    .await;
    assert!(is_error);
    let error = refused["error"].as_str().unwrap();
    assert!(error.contains("at most 1.0 MB together"), "{error}");
    assert!(error.contains("this page needs 3.0 MB"), "{error}");
    assert_eq!(
        server.unfinished_page_uploads(),
        0,
        "the refused upload was dropped"
    );

    server.set_page_quota(EMAIL, 50 * 1024 * 1024);
    server.set_max_pages(1);
    let page = json!({"title": "One", "html": "<p>one</p>"});
    assert!(
        !tool(&daemon, account, &work, "publish_page", page.clone())
            .await
            .0
    );
    let (is_error, refused) = tool(&daemon, account, &work, "publish_page", page).await;
    assert!(is_error);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("already has 1 pages"),
        "{refused}"
    );

    // Signed out: the tools and the app are refused before anything is sent.
    client.call::<method::AuthLogout>(()).await.unwrap();
    let (is_error, refused) = tool(&daemon, account, &work, "list_pages", json!({})).await;
    assert!(is_error);
    assert!(
        refused["error"]
            .as_str()
            .unwrap()
            .contains("sign in to Claude Manager"),
        "{refused}"
    );
    for code in [
        client
            .call::<method::SharePageList>(())
            .await
            .unwrap_err()
            .code,
        client
            .call::<method::SharePageSetEnabled>(SetSharePageEnabled {
                id: MISSING.into(),
                enabled: false,
            })
            .await
            .unwrap_err()
            .code,
        client
            .call::<method::SharePageSetExpiry>(SetSharePageExpiry {
                id: MISSING.into(),
                expires_at: None,
            })
            .await
            .unwrap_err()
            .code,
        client
            .call::<method::SharePageDelete>(SharePageTarget { id: MISSING.into() })
            .await
            .unwrap_err()
            .code,
    ] {
        assert_eq!(code, ErrorCode::AuthRequired);
    }
    daemon.stop().await;
}
