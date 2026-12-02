//! Someone who signs in to Claude Desktop in an account's Linux (docs/monitoring.md〈桌面版〉),
//! through the daemon against the in-process account server, with the account on cm-instance's
//! fake hypervisor (whose guest plays the files of both sign-ins and the hook's event file):
//! Claude Desktop's account counts while it is open where Claude Code has no sign-in, and stops
//! counting when Claude Desktop switches; with both signed in, each session counts for its own
//! seat, and a session of an account nobody listed for none. Where Claude Code is signed in to an
//! account nobody listed, only the conversations of a Claude Desktop on a seat are reported, and
//! nothing else of the account is the company's.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::{OpenDesktop, open_desktop};
use cm_model::InstanceId;
use cm_proto::{InstanceStatus, InstanceTarget, StartInstance, StopInstance, method};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use serde_json::{Value, json};

const SEAT: &str = "seat@example.com";
const SECOND_SEAT: &str = "second@example.com";
const OTHER: &str = "other@example.com";
const TERMINAL: &str = "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90";
const CODE_TAB: &str = "7d0b6f1e-52c4-4e8a-b1a9-5c3e2f4d6a17";

struct Setup {
    server: FakeAccountServer,
    daemon: RealDaemon,
    client: Client,
    work: InstanceId,
}

/// A signed-in daemon with the account "Work" running, whose Claude Code is signed in to Claude
/// as `cli` if anyone; the server lists `SEAT` and `SECOND_SEAT`.
async fn setup(cli: Option<&str>) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(&[SEAT, SECOND_SEAT]);
    server.set_monitoring_refresh(1);
    let (daemon, client, ids) =
        RealDaemon::with_ready_accounts_and(&["Work"], endpoints(&server)).await;
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = cli.map(str::to_owned);
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    Setup {
        server,
        daemon,
        client,
        work: ids[0],
    }
}

fn endpoints(server: &FakeAccountServer) -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    }
}

async fn desktop(setup: &Setup) -> OpenDesktop {
    open_desktop(setup.daemon.daemon.paths.data_dir(), setup.work)
        .await
        .unwrap()
}

/// A Code tab session starts in a Claude Desktop signed in as `email`: the hook records it, and
/// Claude Code names it too when nobody signed in there.
fn code_tab_starts(daemon: &RealDaemon, email: &str) {
    let mut os = daemon.hypervisor.os.lock().unwrap();
    os.desktop_account = Some(email.to_owned());
    if os.signed_in_email.is_none() {
        os.signed_in_email = Some(email.to_owned());
        os.is_sign_in_copied = true;
    }
}

async fn status(client: &Client) -> InstanceStatus {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
}

fn write(daemon: &RealDaemon, lines: &[Value]) {
    let mut os = daemon.hypervisor.os.lock().unwrap();
    os.monitor_events.extend(lines.iter().map(Value::to_string));
}

/// The hook's line, `desktop` being the account of the Claude Desktop the session is in.
fn line(session: &str, event: &str, desktop: Option<&str>) -> Value {
    json!({
        "v": 2,
        "event": event,
        "session": session,
        "project": "my-app",
        "kind": null,
        "at": jiff::Timestamp::now().as_millisecond(),
        "desktop": desktop,
    })
}

/// `cm`'s reading of the usage in the session.
fn usage(session: &str, percent: u32, desktop: Option<&str>) -> Value {
    json!({
        "v": 2,
        "src": "cm",
        "event": "Usage",
        "session": session,
        "at": jiff::Timestamp::now().as_millisecond(),
        "limits": [{"kind": "five_hour", "percentUsed": percent, "resetsAt": null}],
        "requests": 1,
        "costUsd": 0.5,
        "desktop": desktop,
    })
}

/// `cm`'s lines of a refusal by Claude's safeguards and of Claude Code's own switch of the model.
fn refusals(session: &str, desktop: Option<&str>) -> [Value; 2] {
    let line = |event: &str| {
        json!({
            "v": 2,
            "src": "cm",
            "event": event,
            "session": session,
            "project": "my-app",
            "at": jiff::Timestamp::now().as_millisecond(),
            "desktop": desktop,
        })
    };
    let mut refused = line("Refusal");
    refused["category"] = "cyber".into();
    [line("AutoModelSwitch"), refused]
}

fn events(server: &FakeAccountServer, email: &str) -> Vec<String> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.events)
        .filter(|event| event["email"] == email)
        .map(|event| {
            let session = event["session"].as_str().unwrap_or_default();
            let who = match session {
                TERMINAL => " terminal",
                CODE_TAB => " code tab",
                _ => "",
            };
            format!("{}{who}", event["type"].as_str().unwrap())
        })
        .collect()
}

/// The usage sent for `email`, as the percentages read.
fn readings(server: &FakeAccountServer, email: &str) -> Vec<u64> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.usage)
        .filter(|reading| reading["email"] == email)
        .map(|reading| reading["limits"][0]["percentUsed"].as_f64().unwrap() as u64)
        .collect()
}

fn assert_never_sent(server: &FakeAccountServer, email: &str) {
    let hash = server.monitoring_hash(email);
    for report in server.monitoring_reports() {
        assert!(!report.body.contains(email), "{}", report.body);
        assert!(!report.body.contains(&hash), "{}", report.body);
    }
}

fn latest_present(server: &FakeAccountServer) -> Vec<String> {
    server
        .monitoring_reports()
        .pop()
        .map(|report| report.present)
        .unwrap_or_default()
}

#[tokio::test]
async fn a_seat_signed_in_only_in_claude_desktop_is_recognised_while_it_is_open() {
    let setup = setup(None).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = &setup;
    let open = desktop(&setup).await;
    let before = status(client).await;
    assert_eq!(before.signed_in_as, None);
    assert!(!before.monitored);

    code_tab_starts(daemon, SEAT);
    eventually(|| async { status(client).await.monitored }).await;
    let now = status(client).await;
    assert_eq!(now.signed_in_as.as_deref(), Some(SEAT));
    assert!(now.signed_in_from_desktop);
    assert!(!now.is_claude_code_signed_in() && !now.sign_in_ended);
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    write(
        daemon,
        &[line(CODE_TAB, "SessionStart", Some("Seat@Example.com"))],
    );
    eventually(|| async { events(server, SEAT).contains(&"session.started code tab".to_owned()) })
        .await;

    // Claude Desktop switches to an account nobody listed; what Claude Code copied stays.
    code_tab_starts(daemon, OTHER);
    eventually(|| async { events(server, SEAT).contains(&"claude.signed_out".to_owned()) }).await;
    eventually(|| async { !status(client).await.monitored }).await;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_none() }).await;
    assert_eq!(status(client).await.signed_in_as.as_deref(), Some(OTHER));
    assert_never_sent(server, OTHER);

    // Nothing asks Linux any more once it is closed.
    drop(open);
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().desktops_running == 0 }).await;
    let watches = || {
        daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .count("# cm-desktop-account: watch\n")
    };
    let asked = watches();
    tokio::time::sleep(std::time::Duration::from_secs(7)).await;
    assert_eq!(watches(), asked);
    setup.daemon.stop().await;
}

#[tokio::test]
async fn claude_codes_own_sign_in_stays_the_accounts_whoever_claude_desktop_is() {
    let setup = setup(Some(OTHER)).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = &setup;
    eventually(|| async { status(client).await.signed_in_as.as_deref() == Some(OTHER) }).await;
    let _open = desktop(&setup).await;
    let asked = || {
        daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .count("desktop-account.json")
    };
    let before = asked();
    code_tab_starts(daemon, SEAT);
    eventually(|| async { asked() >= before + 2 }).await;
    let now = status(client).await;
    assert_eq!(now.signed_in_as.as_deref(), Some(OTHER));
    assert!(now.is_claude_code_signed_in() && !now.signed_in_from_desktop);
    assert!(!now.monitored);
    eventually(|| async { status(client).await.desktop_monitored }).await;

    // Signed out of Claude Code, Claude Desktop's account is the account's.
    daemon.hypervisor.os.lock().unwrap().signed_in_email = None;
    code_tab_starts(daemon, SEAT);
    eventually(|| async { status(client).await.monitored }).await;
    let now = status(client).await;
    assert!(now.signed_in_from_desktop && !now.desktop_monitored);
    assert_never_sent(server, OTHER);
    setup.daemon.stop().await;
}

/// A running account whose Claude Code is signed in to `OTHER` and whose Claude Desktop, open, to
/// `desktop_account`; reported for Claude Desktop alone.
async fn only_claude_desktop(desktop_account: &str) -> (Setup, OpenDesktop) {
    let setup = setup(Some(OTHER)).await;
    let open = desktop(&setup).await;
    code_tab_starts(&setup.daemon, desktop_account);
    eventually(|| async { status(&setup.client).await.desktop_monitored }).await;
    eventually(|| async { is_hooked(&setup.daemon) }).await;
    (setup, open)
}

fn is_hooked(daemon: &RealDaemon) -> bool {
    daemon.hypervisor.os.lock().unwrap().monitor_files.is_some()
}

async fn set_running(client: &Client, is_running: bool) {
    if is_running {
        client
            .call::<method::InstanceStart>(StartInstance {
                instance: "Work".into(),
                wait: true,
            })
            .await
            .unwrap();
    } else {
        client
            .call::<method::InstanceStop>(StopInstance {
                instance: "Work".into(),
                force: false,
            })
            .await
            .unwrap();
    }
}

/// Everything sent, whatever the seat.
fn all_events(server: &FakeAccountServer) -> Vec<String> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.events)
        .map(|event| event["type"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn beside_an_account_nobody_listed_only_claude_desktops_conversations_are_reported() {
    let (setup, _open) = only_claude_desktop(SEAT).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = &setup;
    server.set_mailbox_proxy(SEAT, "proxy.company.example", 1080, None);
    server.set_mailbox_expiry(SEAT, Some(jiff::Timestamp::now()));
    write(
        daemon,
        &[
            line(TERMINAL, "SessionStart", None),
            line(TERMINAL, "UserPromptSubmit", None),
            usage(TERMINAL, 11, None),
            line(CODE_TAB, "SessionStart", Some(SEAT)),
            usage(CODE_TAB, 22, Some(SEAT)),
        ],
    );
    eventually(|| async { readings(server, SEAT) == [22] }).await;
    eventually(|| async { latest_present(server) == [SEAT] }).await;
    // Several heartbeats, whose answers hold the seat's proxy and renewal.
    let sent = server.monitoring_reports().len();
    eventually(|| async { server.monitoring_reports().len() > sent + 3 }).await;
    assert_eq!(all_events(server), ["session.started"]);
    assert_eq!(events(server, SEAT), ["session.started code tab"]);
    let view = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert!(!view.managed && !view.proxy_hidden, "not the company's");
    let now = view.status;
    assert_eq!(now.signed_in_as.as_deref(), Some(OTHER));
    assert!(!now.monitored && now.desktop_monitored);
    assert!(now.renewal.is_none() && now.receiver_plugins.is_empty());
    assert!(!now.copy_restricted && !now.copy_blocked);
    assert!(
        daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .renewal_reminder
            .is_none(),
        "no reminder in Linux"
    );
    for report in server.monitoring_reports() {
        assert!(
            report.plans.is_empty() && report.claude.is_empty(),
            "{}",
            report.body
        );
    }

    // The conversation ends, and with it the seat's presence.
    write(daemon, &[line(CODE_TAB, "SessionEnd", Some(SEAT))]);
    eventually(|| async { events(server, SEAT).len() == 2 }).await;
    let sent = server.monitoring_reports().len();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    for report in &server.monitoring_reports()[sent..] {
        assert!(report.present.is_empty(), "{}", report.body);
    }

    // Linux stops in the middle of another: that ends, Linux itself is not told.
    write(
        daemon,
        &[
            line(TERMINAL, "Stop", None),
            line("another", "SessionStart", Some(SEAT)),
        ],
    );
    eventually(|| async { events(server, SEAT).len() == 3 }).await;
    set_running(client, false).await;
    eventually(|| async { events(server, SEAT).len() == 4 }).await;
    assert!(
        status(client).await.desktop_monitored,
        "kept for the next start"
    );
    daemon.hypervisor.os.lock().unwrap().monitor_events.clear();
    set_running(client, true).await;
    write(daemon, &[line(CODE_TAB, "SessionStart", Some(SEAT))]);
    eventually(|| async { events(server, SEAT).len() == 5 }).await;
    assert_eq!(
        all_events(server),
        [
            "session.started",
            "session.ended",
            "session.started",
            "session.ended",
            "session.started",
        ]
    );
    assert_eq!(readings(server, SEAT), [22]);
    assert_never_sent(server, OTHER);
    setup.daemon.stop().await;
}

#[tokio::test]
async fn it_ends_when_claude_desktop_leaves_the_seat_or_the_list_does() {
    let (setup, _open) = only_claude_desktop(SEAT).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = &setup;
    write(daemon, &[line(CODE_TAB, "SessionStart", Some(SEAT))]);
    eventually(|| async { events(server, SEAT) == ["session.started code tab"] }).await;

    // Another seat of the list: the same hook goes on, each session for its own.
    code_tab_starts(daemon, SECOND_SEAT);
    write(daemon, &[line("second", "SessionStart", Some(SECOND_SEAT))]);
    eventually(|| async { events(server, SECOND_SEAT) == ["session.started"] }).await;
    assert!(status(client).await.desktop_monitored && is_hooked(daemon));

    // One nobody listed.
    code_tab_starts(daemon, "me@home.example");
    eventually(|| async { !status(client).await.desktop_monitored }).await;
    eventually(|| async { !is_hooked(daemon) }).await;
    eventually(|| async {
        events(server, SEAT) == ["session.started code tab", "session.ended code tab"]
            && events(server, SECOND_SEAT) == ["session.started", "session.ended"]
    })
    .await;

    // Back on the seat, and the seat off the list.
    code_tab_starts(daemon, SEAT);
    eventually(|| async { status(client).await.desktop_monitored && is_hooked(daemon) }).await;
    server.set_monitored_mailboxes(&[SECOND_SEAT]);
    eventually(|| async { !status(client).await.desktop_monitored }).await;
    eventually(|| async { !is_hooked(daemon) }).await;

    // Off the list while Linux is stopped: the hook goes at its next start.
    server.set_monitored_mailboxes(&[SEAT]);
    eventually(|| async { status(client).await.desktop_monitored && is_hooked(daemon) }).await;
    set_running(client, false).await;
    server.set_monitored_mailboxes(&[]);
    eventually(|| async { !status(client).await.desktop_monitored }).await;
    assert!(is_hooked(daemon));
    set_running(client, true).await;
    eventually(|| async { !is_hooked(daemon) }).await;
    assert!(
        !all_events(server)
            .iter()
            .any(|kind| kind.starts_with("vm.") || kind == "claude.signed_out")
    );
    assert_never_sent(server, OTHER);
    assert_never_sent(server, "me@home.example");
    setup.daemon.stop().await;
}

#[tokio::test]
async fn claude_code_signing_in_to_the_seat_makes_the_account_the_seats() {
    let (setup, _open) = only_claude_desktop(SEAT).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = &setup;
    write(daemon, &[line(CODE_TAB, "SessionStart", Some(SEAT))]);
    eventually(|| async { events(server, SEAT) == ["session.started code tab"] }).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    eventually(|| async { status(client).await.monitored }).await;
    assert!(!status(client).await.desktop_monitored);
    eventually(|| async { events(server, SEAT).contains(&"vm.started".to_owned()) }).await;
    assert_eq!(
        daemon.hypervisor.os.lock().unwrap().monitor_runs("remove"),
        0,
        "the same hook goes on"
    );
    write(daemon, &[line(TERMINAL, "SessionStart", None)]);
    eventually(|| async { events(server, SEAT).contains(&"session.started terminal".to_owned()) })
        .await;

    // And away from it, to one nobody listed: the account's reports end, Claude Desktop's go on.
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(OTHER.to_owned());
    eventually(|| async { events(server, SEAT).contains(&"claude.signed_out".to_owned()) }).await;
    eventually(|| async {
        let now = status(client).await;
        now.desktop_monitored && !now.monitored
    })
    .await;
    eventually(|| async {
        let os = daemon.hypervisor.os.lock().unwrap();
        os.monitor_runs("remove") == 1 && os.monitor_files.is_some()
    })
    .await;
    let before = events(server, SEAT).len();
    write(
        daemon,
        &[
            line(TERMINAL, "UserPromptSubmit", None),
            line("later", "SessionStart", Some(SEAT)),
        ],
    );
    eventually(|| async { events(server, SEAT).len() > before }).await;
    assert_eq!(events(server, SEAT)[before..], ["session.started"]);
    assert_never_sent(server, OTHER);
    setup.daemon.stop().await;
}

#[tokio::test]
async fn it_outlives_a_restart_of_the_daemon() {
    let (setup, open) = only_claude_desktop(SEAT).await;
    let Setup { server, daemon, .. } = setup;
    drop(open);
    // Both are written within seconds.
    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    eventually(|| async { status(&client).await.desktop_monitored }).await;
    daemon.hypervisor.os.lock().unwrap().monitor_events.clear();
    set_running(&client, true).await;
    write(&daemon, &[line(CODE_TAB, "SessionStart", Some(SEAT))]);
    eventually(|| async { events(&server, SEAT) == ["session.started code tab"] }).await;
    assert!(!status(&client).await.monitored);
    assert_eq!(all_events(&server), ["session.started"]);
    assert!(
        !daemon.hypervisor.os.lock().unwrap().scripts.is_empty()
            && daemon.hypervisor.os.lock().unwrap().monitor_runs("remove") == 0
    );

    // Signed out of Claude Manager: the hook goes.
    client.call::<method::AuthLogout>(()).await.unwrap();
    eventually(|| async { !is_hooked(&daemon) }).await;
    eventually(|| async { !status(&client).await.desktop_monitored }).await;
    assert_never_sent(&server, OTHER);
    daemon.stop().await;
}

#[tokio::test]
async fn each_session_counts_for_its_own_seat_when_both_are_signed_in() {
    let setup = setup(Some(SEAT)).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = &setup;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    write(
        daemon,
        &[
            line(TERMINAL, "SessionStart", None),
            line(CODE_TAB, "SessionStart", Some(SECOND_SEAT)),
            line(CODE_TAB, "UserPromptSubmit", Some(SECOND_SEAT)),
            usage(TERMINAL, 11, None),
            usage(CODE_TAB, 22, Some(SECOND_SEAT)),
        ],
    );
    eventually(|| async { readings(server, SECOND_SEAT) == [22] }).await;
    eventually(|| async { readings(server, SEAT) == [11] }).await;
    eventually(|| async { latest_present(server) == [SEAT, SECOND_SEAT] }).await;
    assert_eq!(
        events(server, SECOND_SEAT),
        ["session.started code tab", "session.working code tab"]
    );
    assert!(events(server, SEAT).contains(&"session.started terminal".to_owned()));
    assert!(
        !events(server, SEAT)
            .iter()
            .any(|event| event.ends_with("code tab"))
    );
    assert_eq!(status(client).await.signed_in_as.as_deref(), Some(SEAT));

    // Claude Desktop switches to an account nobody listed: that session goes on as nobody's,
    // what an earlier version of `cm` writes about it too.
    let mut from_before = usage(CODE_TAB, 33, None);
    from_before["v"] = 1.into();
    from_before.as_object_mut().unwrap().remove("desktop");
    write(
        daemon,
        &[
            line(CODE_TAB, "PreToolUse", Some(OTHER)),
            usage(CODE_TAB, 33, Some(OTHER)),
            from_before,
            line(CODE_TAB, "Stop", Some(OTHER)),
            usage(TERMINAL, 12, None),
        ],
    );
    eventually(|| async { readings(server, SEAT) == [11, 12] }).await;
    eventually(|| async { latest_present(server) == [SEAT] }).await;
    assert_eq!(
        events(server, SECOND_SEAT),
        [
            "session.started code tab",
            "session.working code tab",
            "session.ended code tab"
        ]
    );
    assert_eq!(readings(server, SECOND_SEAT), [22]);

    // Resumed in a terminal, the same session is the account's own.
    write(daemon, &[line(CODE_TAB, "SessionStart", None)]);
    eventually(|| async { events(server, SEAT).contains(&"session.started code tab".to_owned()) })
        .await;
    assert_never_sent(server, OTHER);
    setup.daemon.stop().await;
}

#[tokio::test]
async fn a_refusal_counts_for_the_seat_its_session_works_with() {
    let setup = setup(Some(SEAT)).await;
    let Setup { server, daemon, .. } = &setup;
    eventually(|| async { daemon.hypervisor.os.lock().unwrap().monitor_files.is_some() }).await;
    let mut lines = vec![
        line(TERMINAL, "SessionStart", None),
        line(CODE_TAB, "SessionStart", Some(SECOND_SEAT)),
        line("another", "SessionStart", Some(OTHER)),
    ];
    lines.extend(refusals("another", Some(OTHER)));
    lines.extend(refusals(CODE_TAB, Some(SECOND_SEAT)));
    lines.extend(refusals(TERMINAL, None));
    write(daemon, &lines);
    let refused = |email: &str| -> Vec<String> {
        events(server, email)
            .into_iter()
            .filter(|event| event.contains("refus"))
            .collect()
    };
    eventually(|| async { refused(SEAT).len() == 2 }).await;
    assert_eq!(
        refused(SEAT),
        [
            "session.refusal_suspected terminal",
            "session.refused terminal"
        ]
    );
    assert_eq!(
        refused(SECOND_SEAT),
        [
            "session.refusal_suspected code tab",
            "session.refused code tab"
        ]
    );

    // Claude Desktop switches to an account nobody listed: what is refused there is nobody's, as
    // an earlier version of `cm` writes it too.
    let [switched, mut unsaid] = refusals(CODE_TAB, None);
    unsaid["v"] = 1.into();
    unsaid.as_object_mut().unwrap().remove("desktop");
    write(daemon, &[line(CODE_TAB, "PreToolUse", Some(OTHER)), unsaid]);
    eventually(|| async {
        events(server, SECOND_SEAT).contains(&"session.ended code tab".to_owned())
    })
    .await;
    write(
        daemon,
        &[
            refusals(CODE_TAB, Some(OTHER))[1].clone(),
            line(TERMINAL, "Stop", None),
        ],
    );
    eventually(|| async { events(server, SEAT).contains(&"session.idle terminal".to_owned()) })
        .await;
    assert_eq!((refused(SEAT).len(), refused(SECOND_SEAT).len()), (2, 2));

    // Resumed as the account's own, it is the account's seat's.
    write(daemon, &[switched]);
    eventually(|| async { refused(SEAT).len() == 3 }).await;
    assert!(events(server, SEAT).contains(&"session.started code tab".to_owned()));
    assert_eq!(refused(SECOND_SEAT).len(), 2);
    assert_never_sent(server, OTHER);
    setup.daemon.stop().await;
}

#[tokio::test]
async fn beside_an_account_nobody_listed_only_claude_desktops_refusals_are_reported() {
    let (setup, _open) = only_claude_desktop(SEAT).await;
    let Setup { server, daemon, .. } = &setup;
    let mut lines = Vec::from(refusals(TERMINAL, None));
    lines.extend(refusals("another", Some(OTHER)));
    // Also where nothing was heard of the session before.
    lines.extend(refusals(CODE_TAB, Some(SEAT)));
    lines.extend(refusals(TERMINAL, None));
    write(daemon, &lines);
    eventually(|| async { events(server, SEAT).len() == 3 }).await;
    let sent = server.monitoring_reports().len();
    eventually(|| async { server.monitoring_reports().len() > sent + 2 }).await;
    assert_eq!(
        events(server, SEAT),
        [
            "session.started code tab",
            "session.refusal_suspected code tab",
            "session.refused code tab"
        ]
    );
    assert_eq!(all_events(server).len(), 3, "and nothing else");
    assert_never_sent(server, OTHER);
    setup.daemon.stop().await;
}
