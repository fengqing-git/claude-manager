//! Claude Code asks whether to work with an API key it was given and never asked about, before it
//! begins: every conversation says that it waits for the person there, whoever started it and
//! however, and shows none of the key. A 駕駛員 is stuck at it, a plugin's conversation ends, and
//! a member stays for as long as the person takes. Once it was answered, the account's sign-ins
//! are read again at once.

use std::time::Duration;

use cm_daemon::testing::{ChatProbe, ProbeLaunch, ProbeStart, next_sign_ins};
use cm_instance::{CliLogin, KeyAnswer, PlaceSignIn, SignInKind, SignIns};
use cm_proto::chat::{
    AttentionReason, ChatAction, ChatCommand, ChatNeed, ConversationState, PermissionModeId,
    TerminalPrompt,
};
use cm_proto::{
    ApiKeyAnswer, ClaudeEngineStanding, ClaudeEngines, ClaudeSignInKind, ErrorCode, InstanceTarget,
    PluginActor, method,
};
use serde_json::json;

use crate::served::Served;
use crate::support::{Run, SESSION, commands_until, file_until, hello, send};

/// The end of the key, as Claude Code shows it: 20 characters.
const END: &str = "madeUpEnd0123456789x";
const QUESTION: &str = "Do you want to use this API key?";
/// What the stand-in for a terminal types by itself as it closes.
const HUNG_UP: &[u8] = b"\n\x04";
const READY_FOR_PLUGINS: &str = r#"{"type":"ready","pluginDir":"/fake/plugin","rendezvous":"/fake/s.json","cli":"2.1.346","marketplace":null,"claimed":false}"#;

/// 2.1.358's question, the cursor on `cursor` (0: Yes, 1: No).
fn question(cursor: usize) -> String {
    let pointer = |at: usize| if at == cursor { "❯" } else { " " };
    let rows = [
        String::new(),
        "─".repeat(100),
        "  Detected a custom API key in your environment".to_owned(),
        String::new(),
        format!("  ANTHROPIC_API_KEY: sk-ant-...{END}"),
        String::new(),
        format!("  {QUESTION}"),
        String::new(),
        format!("  {} Yes", pointer(0)),
        format!("  {} No (recommended)", pointer(1)),
        String::new(),
        "  enter to confirm · esc to cancel".to_owned(),
    ];
    format!("\x1b[H\x1b[2J{}", rows.join("\r\n"))
}

/// What 2.1.358 draws once it was answered.
const GOES_ON: &str = "\x1b[H\x1b[2J Welcome back!\r\n";

fn asked(probe: &ChatProbe) -> Option<TerminalPrompt> {
    match probe.status().status.need {
        Some(ChatNeed::Terminal { reason, prompt, .. }) => {
            assert_eq!(reason, AttentionReason::Dialog);
            prompt
        }
        _ => None,
    }
}

async fn until<T>(what: &str, mut found: impl FnMut() -> Option<T>) -> T {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(found) = found() {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "{what} in time");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn begun(run: &Run, claude: u32) {
    let args = run.ctl_file(&format!("claude-{claude}.args"));
    file_until(&args, |bytes| !bytes.is_empty()).await;
}

fn typed(run: &Run) -> Vec<u8> {
    std::fs::read(run.ctl_file("claude-1.input")).unwrap_or_default()
}

/// The conversation says what it waits for, in the question's own words and with none of the key,
/// and what was sent goes in once its Claude Code went on.
async fn says_so(launch: ProbeLaunch, change: impl FnOnce(&mut ProbeStart)) {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run.chat_with(&host.id, launch, change).await;
    let chat = probe.status().chat;
    probe
        .command(send(&chat, "first", "Fix the login page"), Vec::new())
        .await
        .unwrap();
    begun(&run, 1).await;
    run.screen(1, "a-asked", &question(1));
    let prompt = until("it waits for the person", || asked(&probe)).await;
    assert_eq!(prompt.title, QUESTION);
    let options: Vec<_> = prompt
        .options
        .iter()
        .map(|option| (option.number, option.text.as_str(), option.is_selected))
        .collect();
    assert_eq!(options, [(1, "Yes", false), (2, "No (recommended)", true)]);
    let status = probe.status();
    assert_eq!(status.status.state, ConversationState::NeedsAnswer);
    assert!(!format!("{:?}", status.status).contains(END));

    run.screen(1, "b-on-yes", &question(0));
    let on_yes = || asked(&probe).filter(|prompt| prompt.options[0].is_selected);
    until("the cursor on Yes", on_yes).await;
    assert_eq!(typed(&run), b"", "nobody but the person answers it");

    run.screen(1, "c-goes-on", GOES_ON);
    until("it is over", || asked(&probe).is_none().then_some(())).await;
    let session = probe.status().chat.session;
    run.say(&host.id, &[hello(&session)]);
    commands_until(&run.bridge(&host.id), |command| {
        command["type"] == "fill_prompt"
            && command["text"]
                .as_str()
                .is_some_and(|text| text.contains("Fix the login page"))
    })
    .await;
    run.stop().await;
}

fn new() -> ProbeLaunch {
    ProbeLaunch::New(SESSION.into())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_conversation_waits_for_the_person_at_the_question_about_a_key() {
    says_so(new(), |_| {}).await;
}

/// Unlike the folder, a key may be new wherever it ran before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_taken_up_again_does_too() {
    says_so(ProbeLaunch::Resume(SESSION.into()), |_| {}).await;
}

/// It has its time to get ready again once the person answered.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_stays_at_the_question_for_as_long_as_the_person_takes() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat_with(&host.id, new(), |setup| {
            setup.lead = Some(Duration::from_secs(2));
            setup.is_members = true;
        })
        .await;
    begun(&run, 1).await;
    run.screen(1, "a-asked", &question(1));
    until("it waits for the person", || asked(&probe)).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    let status = probe.status();
    assert!(!status.is_stuck && status.ended.is_none(), "{status:?}");
    assert!(asked(&probe).is_some());
    assert_eq!(typed(&run), b"");
    run.screen(1, "b-goes-on", GOES_ON);
    until("it is over", || asked(&probe).is_none().then_some(())).await;
    until("the bound begins anew", || {
        probe.status().is_stuck.then_some(())
    })
    .await;
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_lead_is_stuck_at_the_question_at_once() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat_with(&host.id, new(), |setup| {
            setup.lead = Some(Duration::from_secs(90));
        })
        .await;
    begun(&run, 1).await;
    run.screen(1, "a-asked", &question(1));
    until("it says so", || probe.status().is_stuck.then_some(())).await;
    assert_eq!(typed(&run), b"", "it is the person's to answer");
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plugins_conversation_ends_at_the_question_unanswered() {
    let run = Run::start().await;
    let host = run.host().await;
    std::fs::write(run.bridge(&host.id).join("ready.json"), READY_FOR_PLUGINS).unwrap();
    let probe = run
        .chat_with(&host.id, new(), |setup| {
            setup.plugin = Some(PluginActor {
                id: "p-tidy".into(),
                slug: "tidy".into(),
                name: "Tidy".into(),
            });
        })
        .await;
    begun(&run, 1).await;
    run.screen(1, "a-asked", &question(1));
    until("it ends", || probe.status().ended).await;
    let status = probe.status();
    assert_eq!(status.refused, Some(ErrorCode::EngineSignedOut));
    assert!(status.is_stuck && !status.is_linked);
    let typed = typed(&run);
    assert!(
        typed.is_empty() || typed == HUNG_UP,
        "nobody answered it: {:?}",
        String::from_utf8_lossy(&typed)
    );
    run.stop().await;
}

/// What its terminal last showed is kept, and told to whoever started it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_ends_at_the_question_keeps_nothing_of_the_key() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run.chat(&host.id, new()).await;
    begun(&run, 1).await;
    run.screen(1, "a-asked", &question(1));
    until("it waits for the person", || asked(&probe)).await;
    std::fs::write(run.ctl_file("claude-1.exit"), "1").unwrap();
    until("it ends", || probe.status().ended).await;
    assert_eq!(probe.status().last_words, None);
    run.stop().await;
}

/// The key may be set while a conversation goes on, and the mode that is chosen then starts its
/// Claude Code again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_whose_claude_is_started_again_waits_there_as_well() {
    let run = Run::start().await;
    let host = run.host().await;
    let probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let bridge = run.bridge(&host.id);
    begun(&run, 1).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;
    let chat = probe.status().chat;
    let full = ChatCommand {
        chat: chat.clone(),
        key: "full".into(),
        action: ChatAction::SetMode {
            mode: PermissionModeId::Bypass,
            confirm_dangerous: true,
        },
        viewer: None,
    };
    probe.command(full, Vec::new()).await.unwrap();
    begun(&run, 2).await;
    run.screen(2, "a-asked", &question(1));
    let prompt = until("it waits for the person", || asked(&probe)).await;
    assert_eq!(prompt.title, QUESTION);
    run.screen(2, "b-goes-on", GOES_ON);
    until("it is over", || asked(&probe).is_none().then_some(())).await;
    run.say(&host.id, &[hello(SESSION)]);
    let sent = send(&chat, "k1", "after the switch");
    probe.command(sent, Vec::new()).await.unwrap();
    commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(probe.status().ended, None);
    run.stop().await;
}

/// An account whose sign-in ended and that has a key: as found, and once the person was asked.
fn keyed(kind: Option<SignInKind>, key: Option<KeyAnswer>) -> SignIns {
    SignIns {
        cli: PlaceSignIn {
            login: CliLogin::Stored,
            kind,
            key,
            email: Some("cli@example.com".into()),
            has_ended: true,
            organization: None,
        },
        ..SignIns::default()
    }
}

impl Served {
    async fn engines(&self) -> ClaudeEngines {
        let target = InstanceTarget {
            instance: self.run.hosts().await[0].instance.to_string(),
        };
        let now = self.app.call::<method::InstanceGet>(target).await.unwrap();
        *now.status.engines.expect("read")
    }

    async fn need(&self, host: &str) -> Option<ChatNeed> {
        let hosts = self.run.hosts().await;
        let found = hosts.into_iter().find(|listed| listed.id == host)?;
        let chat = found.chat?;
        let data = self.run.daemon.paths.data_dir();
        cm_daemon::testing::chat_now(data, &chat)
            .await?
            .ok()?
            .status
            .need
    }

    async fn needs(&self, host: &str, is_needed: bool) {
        crate::common::eventually(|| async { self.need(host).await.is_some() == is_needed }).await;
    }

    /// The account's Linux says something else from now on, which nobody has read yet.
    async fn finds_next(&self, found: SignIns) {
        let instance = self.run.hosts().await[0].instance;
        next_sign_ins(self.run.daemon.paths.data_dir(), instance, found).unwrap();
    }
}

const API: Option<SignInKind> = Some(SignInKind::Api);

/// The account whose own sign-in ended starts its conversation, which asks.
async fn asks(served: &Served) -> String {
    served.signed_in(keyed(API, Some(KeyAnswer::Unasked))).await;
    let (host, _) = served.start_chat(json!({})).await;
    begun(&served.run, 1).await;
    served.run.screen(1, "a-asked", &question(1));
    served.needs(&host, true).await;
    let engines = served.engines().await;
    assert_eq!(engines.api_key, Some(ApiKeyAnswer::Unasked));
    assert_eq!(engines.cli.state, ClaudeEngineStanding::Ready);
    assert_eq!(engines.cli.sign_in_kind, Some(ClaudeSignInKind::Api));
    host
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_no_is_known_at_once_and_starts_no_other_conversation() {
    let served = Served::start().await;
    let host = asks(&served).await;
    served
        .finds_next(keyed(None, Some(KeyAnswer::Refused)))
        .await;
    // For as long as it asks, there is nothing new to read.
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(served.engines().await.api_key, Some(ApiKeyAnswer::Unasked));
    served.run.screen(1, "b-goes-on", GOES_ON);
    served.needs(&host, false).await;
    crate::common::eventually(|| async {
        served.engines().await.api_key == Some(ApiKeyAnswer::Refused)
    })
    .await;
    let engines = served.engines().await;
    assert_eq!(engines.cli.state, ClaudeEngineStanding::Ended);
    assert_eq!(engines.cli.email.as_deref(), Some("cli@example.com"));

    let (second, _) = served.start_chat(json!({})).await;
    let error = served.refused(&second).await;
    assert_eq!(error.code, ErrorCode::EngineSignInEnded);
    assert!(!served.run.ctl_file("claude-2.args").exists());
    served.stop().await;
}

/// Its plugin may be up before the screen is looked at again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_yes_is_known_once_its_plugin_is_up() {
    let served = Served::start().await;
    let host = asks(&served).await;
    served.finds_next(keyed(API, None)).await;
    served.run.say(&host, &[hello(SESSION)]);
    crate::common::eventually(|| async { served.engines().await.api_key.is_none() }).await;
    let engines = served.engines().await;
    assert_eq!(engines.cli.state, ClaudeEngineStanding::Ready);
    assert_eq!(engines.cli.sign_in_kind, Some(ClaudeSignInKind::Api));
    served.needs(&host, false).await;
    served.stop().await;
}
