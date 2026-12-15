//! A team's 駕駛員 conversation gets going with nobody at its terminal: Claude Code's folder trust
//! prompt is answered "Yes, I trust this folder" by the runner, once it settled, and only for a
//! lead; a lead stuck on a screen it cannot get past says so. A plugin's conversation that meets
//! the prompt ends unanswered, with `folder_not_trusted`; an ordinary chat leaves it to the person.
//! Neither a lead's nor a plugin's opens `/model` to read the models' names.

use std::time::Duration;

use cm_daemon::testing::{ProbeLaunch, ProbeStart};
use cm_proto::chat::ChatRef;
use cm_proto::{ErrorCode, PluginActor};
use nix::sys::signal::kill;
use nix::unistd::Pid;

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

/// What the bridge says once ready, of a Claude Code a plugin's conversation runs on
/// (`plugin_tier::is_new_enough`).
const READY_FOR_PLUGINS: &str = r#"{"type":"ready","pluginDir":"/fake/plugin","rendezvous":"/fake/s.json","cli":"2.1.346","marketplace":null,"claimed":false}"#;

fn tidy() -> PluginActor {
    PluginActor {
        id: "p-tidy".into(),
        slug: "tidy".into(),
        name: "Tidy".into(),
    }
}

fn pid_in(file: &std::path::Path) -> Pid {
    let text = std::fs::read_to_string(file).unwrap();
    Pid::from_raw(text.trim().parse().unwrap())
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
    started_with(run, host, |setup| setup.lead = lead).await
}

async fn started_with(
    run: &Run,
    host: &str,
    change: impl FnOnce(&mut ProbeStart),
) -> (cm_daemon::testing::ChatProbe, ChatRef) {
    let probe = run
        .chat_with(host, ProbeLaunch::New(SESSION.into()), change)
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
    assert_eq!((probe.status().ended, probe.status().refused), (None, None));
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_conversation_at_the_trust_prompt_ends_unanswered() {
    let run = Run::start().await;
    let host = run.host().await;
    std::fs::write(run.bridge(&host.id).join("ready.json"), READY_FOR_PLUGINS).unwrap();
    let probe = run
        .chat_with(&host.id, ProbeLaunch::New(SESSION.into()), |setup| {
            setup.plugin = Some(tidy());
        })
        .await;
    let chat = probe.status().chat;
    probe
        .command(send(&chat, "first", "Tidy up the notes"), Vec::new())
        .await
        .unwrap();
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    let claude = pid_in(&run.ctl_file("claude-1.pid"));
    run.screen(1, "a-trust", &trust_prompt(0));
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while probe.status().ended.is_none() || kill(claude, None).is_ok() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "it ends, and its claude with it: {:?}",
            probe.status()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let status = probe.status();
    assert_eq!(status.refused, Some(ErrorCode::FolderNotTrusted));
    assert!(!status.is_linked);
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, DOWN) && !contains(&typed, b"\r"),
        "nobody answered it: {:?}",
        String::from_utf8_lossy(&typed)
    );
    run.stop().await;
}

/// Its first message goes in after `hello`, with no `/model` typed before it.
async fn opens_no_model_menu(change: impl FnOnce(&mut ProbeStart)) {
    let run = Run::start().await;
    let host = run.host().await;
    let bridge = run.bridge(&host.id);
    std::fs::write(bridge.join("ready.json"), READY_FOR_PLUGINS).unwrap();
    let _started = started_with(&run, &host.id, change).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    let typed = typed(&run).await;
    assert!(
        !contains(&typed, b"/model"),
        "{:?}",
        String::from_utf8_lossy(&typed)
    );
    run.stop().await;
}

/// Nobody may be at its terminal to close the menu.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_leads_conversation_never_opens_the_model_menu() {
    opens_no_model_menu(|setup| setup.lead = Some(Duration::from_secs(90))).await;
}

/// It never changes its model, and its `/model` is off.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_conversation_never_opens_the_model_menu() {
    opens_no_model_menu(|setup| setup.plugin = Some(tidy())).await;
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
