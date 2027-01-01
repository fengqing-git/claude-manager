//! A resumed conversation another account started (docs/cross-account.md): Claude Code asks in
//! the terminal, and the runner, which answers nothing in this version, says so in
//! `chat.desktop` with both accounts' names, leaves every key to the person at the terminal,
//! and takes the notice back once the question is gone.

use std::time::Duration;

use bytes::Bytes;
use cm_daemon::testing::{ChatProbe, ProbeLaunch};
use cm_proto::chat::desktop::{AccountDialogReason, DesktopAccountDialog};

use crate::support::{Run, SESSION, WAIT, contains, file_until};

const RULE: &str =
    "▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔▔";

/// 2.1.330's first screen at 80 columns, as recorded, the cursor on `Exit Claude Code`.
pub fn recorded_question() -> String {
    let rows = [
        RULE,
        "  This session belongs to another account",
        "",
        "  Started as    alice@example.com (Acme)",
        "  Logged in as  bob@example.com (Acme)",
        "",
        "  ❯ Exit Claude Code",
        "    Change login",
        "    Copy to bob@example.com (Acme) and continue",
        "",
        "",
        "  Enter to confirm · Esc to exit",
    ];
    format!("\x1b[H\x1b[2J{}", rows.join("\r\n"))
}

/// A question drawn in a way the app does not know, its title the same.
fn other_question() -> String {
    recorded_question().replace("Change login", "Sign in as someone else")
}

/// What Claude Code draws once the question is answered.
pub const PROMPT: &str = "\x1b[H\x1b[2J❯ \r\n  ? for shortcuts";

async fn notice_until(
    probe: &ChatProbe,
    enough: impl Fn(Option<&DesktopAccountDialog>) -> bool,
) -> Option<DesktopAccountDialog> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let notice = probe.desktop().await.unwrap().account_dialog;
        if enough(notice.as_ref()) {
            return notice;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the notice never changed: {notice:#?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn typed(run: &Run) -> Vec<u8> {
    std::fs::read(run.ctl_file("claude-1.input")).unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_question_is_explained_and_the_person_answers_it_at_the_terminal() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.screen(1, "a-question", &recorded_question());

    let notice = notice_until(&probe, |notice| notice.is_some())
        .await
        .unwrap();
    assert_eq!(notice.reason, AccountDialogReason::Unknown);
    assert_eq!(
        notice.started_as.as_deref(),
        Some("alice@example.com (Acme)")
    );
    assert_eq!(
        notice.signed_in_as.as_deref(),
        Some("bob@example.com (Acme)")
    );
    assert_eq!(notice.organization, None);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let before = typed(&run);
    assert!(
        !contains(&before, b"\x1b[B") && !contains(&before, b"\r"),
        "the app pressed nothing: {:?}",
        String::from_utf8_lossy(&before)
    );

    let pane = run.terminal(&host.id).await;
    pane.control()
        .send_input(Bytes::from_static(b"\x1b[B\x1b[B\r"))
        .await
        .unwrap();
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, b"\x1b[B\x1b[B\r")
    })
    .await;
    assert!(!probe.status().is_stuck);
    run.screen(1, "b-answered", PROMPT);
    notice_until(&probe, |notice| notice.is_none()).await;
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_drawn_otherwise_is_still_explained() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.screen(1, "a-question", &other_question());
    let notice = notice_until(&probe, |notice| notice.is_some())
        .await
        .unwrap();
    assert_eq!(notice.reason, AccountDialogReason::Unknown);
    run.screen(1, "b-answered", PROMPT);
    notice_until(&probe, |notice| notice.is_none()).await;
    run.stop().await;
}

/// The daemon's own is left for a new one at the question (`crew`), a person's is theirs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_daemons_own_says_that_it_waits_at_the_question() {
    for is_owned in [true, false] {
        let run = Run::start().await;
        let host = run.host().await;
        let probe = run
            .chat_with(&host.id, ProbeLaunch::Resume(SESSION.into()), |setup| {
                setup.lead = is_owned.then_some(Duration::from_secs(90));
            })
            .await;
        file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
        assert!(!probe.status().asks_whose);
        run.screen(1, "a-question", &recorded_question());
        notice_until(&probe, |notice| notice.is_some()).await;
        let is_said = async {
            while probe.status().asks_whose != is_owned {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(WAIT, is_said)
            .await
            .expect("it says whether it waits there");
        assert!(!contains(&typed(&run), b"\r"));
        run.screen(1, "b-answered", PROMPT);
        notice_until(&probe, |notice| notice.is_none()).await;
        assert!(!probe.status().asks_whose);
        run.stop().await;
    }
}
