//! Reports an account's Claude sends by itself with the built-in `cm-feedback` tool, end to end
//! against the in-process stand-in for the account server: the same gathering, cleaning and
//! upload as the report form (the company's hidden proxy, set through a listed mailbox seat on
//! cm-instance's fake hypervisor, is masked in the logs and in Claude's own text), the files
//! the form picks for a bug about that account, a screenshot read by the real reader program
//! (run on this computer in place of Linux), the `feedback.claudeSent` event, the kept copy the
//! app shows, the limits, and that the report form's drafts are left alone. Nothing reaches the
//! real server: the tool is called through `cm_daemon::testing`, the hub is covered by
//! `src/mcp/feedback_tests.rs`.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::{Cursor, Read};
use std::path::Path;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeAccountServer, FakeFeedback};
use cm_proto::{
    ClaudeFeedbackTarget, Event, InstanceTarget, InstanceView, PrepareFeedback, RESET_CONFIRMATION,
    ResetParams, StartInstance, StopInstance, method,
};
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use common::{TestDaemon, eventually, next_event};
use serde_json::{Value, json};

const HIDDEN_HOST: &str = "hidden-gw.claude-report.test";
const HIDDEN_USER: &str = "corp-route-user";
const HIDDEN_PASSWORD: &str = "corp-route-pass-77";
const TOKEN: &str = "sk-ant-api03-PlantedTokenValue123456";
const SEAT: &str = "seat@example.com";
/// What a test plants that must never reach the server.
const SECRETS: [&str; 4] = [
    HIDDEN_HOST,
    HIDDEN_USER,
    HIDDEN_PASSWORD,
    "PlantedTokenValue",
];

async fn view(client: &Client, name: &str) -> InstanceView {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
}

/// `Work` is company-managed, as in `tests/feedback.rs`: its Linux signs in to a seat the
/// company lists and the company sets its SOCKS5 proxy. `Spare` is another account.
async fn daemon(server: &FakeAccountServer) -> (RealDaemon, Client, Vec<cm_model::InstanceId>) {
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    server.set_mailbox_proxy_floor(cm_proto::VERSION);
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    };
    let (daemon, client, ids) =
        RealDaemon::with_ready_accounts_and(&["Work", "Spare"], endpoints).await;
    membership::sign_in(&client, server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async { view(&client, "Work").await.managed }).await;
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    server.set_mailbox_proxy(
        SEAT,
        HIDDEN_HOST,
        41_000,
        Some((HIDDEN_USER, HIDDEN_PASSWORD)),
    );
    eventually(|| async { server.mailbox_proxy(SEAT).unwrap().applied == 1 }).await;
    assert!(view(&client, "Work").await.proxy_hidden);
    (daemon, client, ids)
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn plant(daemon: &TestDaemon, accounts: &[cm_model::InstanceId]) {
    let line = format!(
        "2026-11-17T08:00:00Z WARN cm_daemon: proxy {HIDDEN_HOST}:41000 user {HIDDEN_USER} pass {HIDDEN_PASSWORD} failed, Bearer {TOKEN}\n"
    );
    let today = jiff::Zoned::now().date();
    write(
        &daemon.paths.log_dir().join(format!("daemon.{today}.log")),
        &line,
    );
    for account in accounts {
        let instance = daemon.paths.instance_dir(*account);
        write(&instance.join("vm/console.log"), &line);
        write(
            &instance.join("browser/Crashpad/completed/0b1c.dmp"),
            "MDMP raw page memory",
        );
    }
}

fn png(path: &Path) {
    let picture = image::RgbaImage::from_pixel(40, 24, image::Rgba([200, 30, 30, 255]));
    let mut bytes = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn unzip(report: &FakeFeedback) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(report.received.clone())).unwrap();
    (0..zip.len())
        .map(|index| {
            let mut entry = zip.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

/// Calls the tool as `account`'s Claude; `(isError, the JSON it answered)`.
async fn submit(
    daemon: &TestDaemon,
    account: cm_model::InstanceId,
    cwd: &str,
    arguments: Value,
) -> (bool, Value) {
    let answer = cm_daemon::testing::claude_feedback(
        daemon.paths.data_dir(),
        account,
        cwd,
        "submit_feedback",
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

#[tokio::test]
async fn claude_reports_like_the_form_and_the_person_sees_what_went() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let (real, client, ids) = daemon(&server).await;
    let (work, spare) = (ids[0], ids[1]);
    let daemon = &real.daemon;
    plant(daemon, &ids);
    let shots = tempfile::tempdir().unwrap();
    let shots = shots.path().canonicalize().unwrap();
    png(&shots.join("shot.png"));
    let cwd = shots.to_str().unwrap();

    // The person's open report form keeps its draft whatever Claude sends.
    let draft = client
        .call::<method::FeedbackPrepare>(PrepareFeedback {
            summary: "Claude Manager".into(),
        })
        .await
        .unwrap();
    let events_client = real.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();

    let (is_error, answer) = submit(
        daemon,
        work,
        cwd,
        json!({
            "kind": "bug",
            "summary": format!("Browser tool fails behind {HIDDEN_HOST}"),
            "details": format!("The proxy user {HIDDEN_USER} with {TOKEN} gets ECONNRESET."),
            "steps": "1. Start the account\n2. Open a page with the browser tool",
            "expected": "The page opens",
            "screenshots": ["shot.png"],
        }),
    )
    .await;
    assert!(!is_error, "{answer}");
    let reference = answer["reference"].as_str().unwrap().to_owned();
    assert_eq!(reference.len(), 8);
    assert_eq!(answer["attached"]["screenshots"], 1);

    let reports = server.feedback();
    assert_eq!(reports.len(), 1);
    let sent = &reports[0];
    assert_eq!(sent.reference, reference);
    assert_eq!(sent.status, "new");
    assert_eq!(sent.kind, "bug");
    assert_eq!(sent.account, Some((work.to_string(), "Work".to_owned())));
    assert!(
        sent.title.starts_with("Browser tool fails behind"),
        "{}",
        sent.title
    );
    assert!(
        sent.description.contains("1. Start the account"),
        "{}",
        sent.description
    );
    assert!(
        sent.description.contains("cm-feedback"),
        "{}",
        sent.description
    );
    for secret in SECRETS {
        assert!(!sent.title.contains(secret), "{secret} in the title");
        assert!(
            !sent.description.contains(secret),
            "{secret} in the description"
        );
    }
    let entries = unzip(sent);
    let names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    let today = jiff::Zoned::now().date();
    for expected in [
        "manifest.json".to_owned(),
        "diagnostics.txt".to_owned(),
        "system.json".to_owned(),
        format!("logs/daemon/daemon.{today}.log"),
        "accounts/claude1/linux/console.log".to_owned(),
        "images/01.png".to_owned(),
    ] {
        assert!(
            names.contains(&expected.as_str()),
            "{expected} missing from {names:?}"
        );
    }
    assert!(
        !names
            .iter()
            .any(|name| name.starts_with("accounts/claude2/")),
        "another account's files stay: {names:?}"
    );
    assert!(
        !names.iter().any(|name| name.ends_with(".dmp")),
        "{names:?}"
    );
    for (name, bytes) in &entries {
        let text = String::from_utf8_lossy(bytes);
        for secret in SECRETS {
            assert!(
                !text.contains(secret),
                "{secret} reached the server in {name}"
            );
        }
    }
    let manifest: Value = serde_json::from_slice(
        &entries
            .iter()
            .find(|(name, _)| name == "manifest.json")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(manifest["sentBy"]["tool"], "cm-feedback");
    assert!(manifest["redactions"]["hiddenProxy"].as_u64().unwrap() >= 2);

    let Event::FeedbackClaudeSent(announced) = next_event(&mut events, |event| {
        matches!(event, Event::FeedbackClaudeSent(_))
    })
    .await
    else {
        unreachable!();
    };
    assert_eq!(announced.reference, reference);
    assert_eq!(announced.account, "Work");
    assert_eq!(announced.instance, work);
    let listed = client.call::<method::FeedbackClaudeList>(()).await.unwrap();
    assert_eq!(listed, [*announced.clone()]);
    let shown = client
        .call::<method::FeedbackClaudeGet>(ClaudeFeedbackTarget {
            id: announced.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(shown.description, sent.description);
    assert_eq!(shown.summary.title, sent.title);
    let shown_names: Vec<&str> = shown.items.iter().map(|item| item.name.as_str()).collect();
    let sent_files: Vec<&str> = names
        .iter()
        .copied()
        .filter(|name| *name != "manifest.json" && !name.starts_with("images/"))
        .collect();
    assert_eq!(shown_names, sent_files);
    assert_eq!(shown.images.len(), 1);
    assert_eq!(
        std::fs::read(&shown.images[0].path).unwrap(),
        entries
            .iter()
            .find(|(name, _)| name == "images/01.png")
            .unwrap()
            .1
    );
    assert!(
        shown.images[0]
            .preview
            .starts_with("data:image/jpeg;base64,")
    );
    assert_eq!(
        client
            .call::<method::FeedbackClaudeGet>(ClaudeFeedbackTarget { id: "../x".into() })
            .await
            .unwrap_err()
            .code,
        cm_proto::ErrorCode::NotFound
    );

    // A suggestion carries no logs unless asked; the same summary is refused for a day.
    let (is_error, answer) = submit(
        daemon,
        spare,
        "/home/me",
        json!({"kind": "suggestion", "summary": "Sort accounts by name", "details": "A sort menu."}),
    )
    .await;
    assert!(!is_error, "{answer}");
    let suggestion = &server.feedback()[1];
    assert_eq!(suggestion.kind, "suggestion");
    assert!(suggestion.bundle.is_none() && suggestion.received.is_empty());
    assert_eq!(
        suggestion.account,
        Some((spare.to_string(), "Spare".to_owned()))
    );
    let (is_error, answer) = submit(
        daemon,
        work,
        "/home/me",
        json!({"kind": "suggestion", "summary": "sort ACCOUNTS by name", "details": "Again."}),
    )
    .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("already sent as"),
        "{answer}"
    );

    // Three an hour from one account, and each answer says how many are left.
    for (summary, left) in [("Second problem", 1), ("Third problem", 0)] {
        let (is_error, answer) = submit(
            daemon,
            work,
            "/home/me",
            json!({"kind": "bug", "summary": summary, "details": "d", "include_logs": false}),
        )
        .await;
        assert!(!is_error, "{answer}");
        assert_eq!(answer["left"]["thisAccount"]["reports"], left, "{answer}");
        assert_eq!(
            answer["left"]["allAccounts"]["reports"],
            left + 2,
            "{answer}"
        );
        assert!(answer["left"]["thisAccount"]["oneMoreAfter"].is_string());
        let message = answer["message"].as_str().unwrap();
        assert!(
            message.contains(&format!("Reports left now: {left} (one more after ")),
            "{message}"
        );
    }
    let (is_error, answer) = submit(
        daemon,
        work,
        "/home/me",
        json!({"kind": "bug", "summary": "Fourth problem", "details": "d"}),
    )
    .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("at most 3 reports an hour"),
        "{answer}"
    );
    assert_eq!(server.feedback().len(), 4);

    // Claude's own folders went; the person's draft stayed.
    let drafts = daemon.paths.cache_dir().join("feedback");
    let left: Vec<String> = std::fs::read_dir(&drafts)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(left, std::slice::from_ref(&draft.id));

    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(
        client
            .call::<method::FeedbackClaudeList>(())
            .await
            .unwrap()
            .is_empty()
    );
    real.stop().await;
}

#[tokio::test]
async fn nothing_goes_without_a_sign_in() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let account = common::create_instance(&client, "Work", None)
        .await
        .instance
        .id;
    let (is_error, answer) = submit(
        &daemon,
        account,
        "/home/me",
        json!({"kind": "bug", "summary": "s", "details": "d"}),
    )
    .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("sign in to Claude Manager"),
        "{answer}"
    );
    assert!(
        client
            .call::<method::FeedbackClaudeList>(())
            .await
            .unwrap()
            .is_empty()
    );
    let tools = cm_daemon::testing::claude_feedback_tools();
    assert_eq!(tools[0]["name"], "submit_feedback");
    daemon.stop().await;
}
