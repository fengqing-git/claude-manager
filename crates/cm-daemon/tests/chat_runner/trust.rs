//! A team's 駕駛員 conversation gets going with nobody at its terminal: Claude Code's folder trust
//! prompt is answered "Yes, I trust this folder" by the runner, once it settled, and only for a
//! lead; a lead stuck on a screen it cannot get past says so.

use std::time::Duration;

use cm_daemon::testing::ProbeLaunch;
use cm_proto::chat::ChatRef;

use crate::support::{Run, SESSION, commands_until, contains, file_until, hello, send};

const DOWN: &[u8] = b"\x1b[B";

/// 2.1.332's trust prompt at 100 columns, the cursor on `cursor` (0: No, 1: Yes).
fn trust_prompt(cursor: usize) -> String {
    let pointer = |at: usize| if at == cursor { "❯" } else { " " };
    let rows = [
        format!(" {}", "─".repeat(98)),
        " Accessing workspace:".to_owned(),
        String::new(),
        " /Volumes/Data/test".to_owned(),
        String::new(),
        " Quick safety check: Is this a project you created or one you trust? (Like your own code, a"
            .to_owned(),
        " well-known open source project, or work from your team). If not, take a moment to review"
            .to_owned(),
        " what's in this folder first.".to_owned(),
        String::new(),
        " Claude Code'll be able to read, edit, and execute files here.".to_owned(),
        String::new(),
        " Security guide".to_owned(),
        String::new(),
        format!(" {} No, exit", pointer(0)),
        format!(" {} Yes, I trust this folder", pointer(1)),
        String::new(),
        " Enter to confirm · Esc to cancel".to_owned(),
    ];
    format!("\x1b[H\x1b[2J{}", rows.join("\r\n"))
}

async fn typed(run: &Run) -> Vec<u8> {
    std::fs::read(run.ctl_file("claude-1.input")).unwrap_or_default()
}

/// `claude` started, with the first message waiting for its plugin.
async fn started(
    run: &Run,
    host: &str,
    lead: Option<Duration>,
) -> (cm_daemon::testing::ChatProbe, ChatRef) {
    let probe = run
        .chat_with(host, ProbeLaunch::New(SESSION.into()), |setup| {
            setup.lead = lead;
        })
        .await;
    let chat = probe.status().chat;
    probe
        .command(send(&chat, "first", "Fix the login page"), Vec::new())
        .await
        .unwrap();
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    (probe, chat)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_leads_trust_prompt_is_answered_yes_and_its_first_message_goes_in() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(90))).await;
    run.screen(1, "a-trust", &trust_prompt(0));
    // Not at once: the prompt refuses keys for a moment after it opens.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(typed(&run).await.is_empty(), "nothing before it settled");
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, DOWN)
    })
    .await;
    assert!(
        !contains(&typed(&run).await, b"\r"),
        "Enter waits for the cursor to show on Yes"
    );
    run.screen(1, "b-on-yes", &trust_prompt(1));
    file_until(&run.ctl_file("claude-1.input"), |bytes| {
        bytes
            .windows(DOWN.len())
            .position(|window| window == DOWN)
            .is_some_and(|at| bytes[at..].contains(&b'\r'))
    })
    .await;
    // Claude Code goes on: its plugin says hello, and the message that waited goes in.
    run.say(&host.id, &[hello(SESSION)]);
    let bridge = run.bridge(&host.id);
    commands_until(&bridge, |command| {
        command["type"] == "fill_prompt"
            && command["text"]
                .as_str()
                .is_some_and(|text| text.contains("Fix the login page"))
    })
    .await;
    assert!(probe.status().is_linked);
    assert!(!probe.status().is_stuck);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ordinary_chats_trust_prompt_is_left_to_the_person() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, None).await;
    run.screen(1, "a-trust", &trust_prompt(0));
    tokio::time::sleep(Duration::from_millis(2500)).await;
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "{:?}",
        String::from_utf8_lossy(&typed)
    );
    assert!(!probe.status().is_stuck);
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_stuck_on_a_screen_it_cannot_get_past_says_so() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(2))).await;
    run.screen(
        1,
        "a-other",
        "\x1b[H\x1b[2J Something Claude Manager has never seen\r\n ❯ Go on\r\n   Stop",
    );
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while !probe.status().is_stuck {
        assert!(
            tokio::time::Instant::now() < deadline,
            "it says it is stuck"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!probe.status().is_linked);
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "nothing typed into what it cannot read"
    );
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_whose_claude_would_not_start_says_what_its_terminal_showed() {
    let run = Run::start().await;
    let host = run.host().await;
    let (probe, _) = started(&run, &host.id, Some(Duration::from_secs(90))).await;
    let refusal = "is newer than the maximum version (2.1.300) allowed by your organization.";
    run.screen(
        1,
        "a-refusal",
        &format!("\x1b[H\x1b[2JClaude Code 2.1.332 {refusal}\r\n"),
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    std::fs::write(run.ctl_file("claude-1.exit"), "1").unwrap();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    while probe.status().ended.is_none() {
        assert!(tokio::time::Instant::now() < deadline, "it ends");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let words = probe.status().last_words.unwrap_or_default();
    assert!(
        words.contains("newer than the maximum version"),
        "{words:?}"
    );
    run.stop().await;
}
