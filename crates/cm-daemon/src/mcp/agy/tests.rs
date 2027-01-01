//! What an account's agy is given, over the bridge's own fixtures: a Linux that only plays the
//! hub.
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use cm_instance::{AgyInstall, AgyPlugin, AgyTools};
use cm_model::InstanceId;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use super::account;
use super::opening::{ConversationTools, Given, Opening, Tooled, Tools};
use crate::chat::runners::OwnServer;
#[cfg(feature = "fake")]
use crate::mcp::Target;
use crate::mcp::codex::{ConversationToken, LEAD, SESSIONS, TASK};
use crate::mcp::pipe::testing;
use crate::mcp::session::NoTools;
use crate::mcp::tests::{FakeLinux, fixture, listening};
use crate::mcp::{AccountBridge, McpHost, serve};

/// How often the account's servers are looked at here.
const LOOK: Duration = Duration::from_millis(20);
const HOST: &str = "aa4e2c1a7b3d4e5f8a9b1c2d3e4f5a6b";
const SHOWN: &str = "aa4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

struct Account {
    install: watch::Sender<AgyInstall>,
    given: mpsc::UnboundedReceiver<AgyTools>,
    /// Nothing can be written into its Linux.
    is_full: Arc<AtomicBool>,
}

impl Account {
    /// Without agy at first.
    fn new(host: &Arc<McpHost>, bridge: &Arc<AccountBridge>) -> Self {
        let (host, bridge) = (Arc::clone(host), Arc::clone(bridge));
        let (install, installed) = watch::channel(AgyInstall::Waiting);
        let (gives, given) = mpsc::unbounded_channel();
        let is_full = Arc::new(AtomicBool::default());
        let refuses = Arc::clone(&is_full);
        tokio::spawn(async move {
            let write = |tools| {
                let _ = gives.send(tools);
                let refused = refuses.load(Ordering::Relaxed);
                std::future::ready(match refused {
                    true => Err("no space left".to_owned()),
                    false => Ok(()),
                })
            };
            account::looking(LOOK, &host, &bridge, installed, write).await;
        });
        Self {
            install,
            given,
            is_full,
        }
    }

    fn has_agy(&self) {
        let version = "1.6.6".to_owned();
        self.install.send_replace(AgyInstall::Ready { version });
    }

    async fn next(&mut self) -> AgyTools {
        let next = tokio::time::timeout(Duration::from_secs(10), self.given.recv());
        next.await.expect("it was given nothing").unwrap()
    }

    async fn next_names(&mut self) -> Vec<String> {
        self.next().await.servers.keys().cloned().collect()
    }

    /// Whether it is given nothing, however often it is looked at.
    async fn is_left_alone(&mut self) -> bool {
        tokio::time::timeout(LOOK * 10, self.given.recv())
            .await
            .is_err()
    }
}

async fn start_hub(host: &Arc<McpHost>, bridge: &Arc<AccountBridge>) {
    let (pipe, hub) = testing::pipe();
    tokio::spawn(serve(
        pipe,
        Arc::clone(bridge),
        Arc::clone(host),
        Arc::new(FakeLinux(mpsc::unbounded_channel().0)),
        CancellationToken::new(),
    ));
    tokio::spawn(listening(hub));
    let _ = bridge.hub_runs().wait_for(|runs| *runs).await;
}

#[tokio::test]
async fn the_account_is_given_its_tools_and_again_once_they_are_others() {
    let fixture = fixture().await;
    let (host, sharing) = (&fixture.host, fixture.sharing);
    let bridge = AccountBridge::new(sharing);
    start_hub(host, &bridge).await;
    let mut account = Account::new(host, &bridge);
    assert!(account.is_left_alone().await, "it has no agy yet");
    account.has_agy();
    let tools = account.next().await;
    let timeout = 100_000;
    let bridged = |id: &str| {
        let command = "/usr/local/libexec/cm/agy-mcp";
        json!({ "command": command, "args": [id], "timeoutSeconds": timeout })
    };
    let expected = json!({
        "cm": bridged(SESSIONS),
        "crew": bridged(LEAD),
        "echo": bridged("user:echo"),
        "remote": {
            "serverUrl": "https://mcp.example.com/mcp",
            "headers": { "Authorization": "Bearer secret-token" },
            "timeoutSeconds": timeout,
        },
        "task": bridged(TASK),
        "web": { "serverUrl": "http://127.0.0.1:41000/mcp", "timeoutSeconds": timeout },
    });
    let servers = serde_json::Value::Object(tools.servers);
    pretty_assertions::assert_eq!(servers, expected);
    assert_eq!(tools.approved, ["mcp__task", "mcp__crew", "mcp__cm"]);
    assert!(account.is_left_alone().await, "it has them already");

    host.set_enabled("user:echo", sharing, false).await.unwrap();
    let names = account.next_names().await;
    assert_eq!(names, ["cm", "crew", "remote", "task", "web"]);

    // The plugin goes when agy is taken out.
    account.install.send_replace(AgyInstall::Waiting);
    assert!(account.is_left_alone().await);
    account.has_agy();
    assert_eq!(account.next_names().await, names);

    // What does not get there is tried until it does.
    account.is_full.store(true, Ordering::Relaxed);
    host.set_enabled("user:echo", sharing, true).await.unwrap();
    for _ in 0..3 {
        assert_eq!(account.next().await.servers.len(), 6);
    }
    account.is_full.store(false, Ordering::Relaxed);
    let settled = async { while !account.is_left_alone().await {} };
    let settled = tokio::time::timeout(Duration::from_secs(10), settled);
    settled.await.expect("it has them now");
}

/// The hook and what agy is told come with them: those are not to be late.
#[tokio::test]
async fn it_waits_for_no_hub_and_gets_what_needs_one_once_it_runs() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    let mut account = Account::new(&fixture.host, &bridge);
    account.has_agy();
    let names = account.next_names().await;
    assert_eq!(names, ["cm", "crew", "echo", "remote", "task"]);
    assert!(account.is_left_alone().await);
    start_hub(&fixture.host, &bridge).await;
    let names = account.next_names().await;
    assert_eq!(names, ["cm", "crew", "echo", "remote", "task", "web"]);
}

/// Everybody has these servers in their list. The crew's refuse who is in no run, the one for
/// sub-sessions whoever is in one, and all of them a terminal.
#[tokio::test]
async fn a_conversations_own_servers_refuse_whoever_they_are_not_for() {
    let fixture = fixture().await;
    let (host, account) = (&fixture.host, fixture.sharing);
    let known = host.conversations();
    let shown = ConversationToken::parse(SHOWN).unwrap();
    let refused = async |token: Option<&ConversationToken>, server: &str| {
        let target = host.target_of(account, token, server, Some("/work")).await;
        target.is_err_and(|why| why == "these tools are not open to this conversation")
    };
    for server in [TASK, LEAD, SESSIONS] {
        assert!(refused(None, server).await, "{server}");
    }
    // Nobody opened such a conversation here.
    for server in [TASK, LEAD] {
        assert!(refused(Some(&shown), server).await, "{server}");
    }
    let member = OwnServer::Member("builtin:task/1/2".to_owned());
    assert!(known.begins(account, HOST, SESSION, Some(&member)));
    assert!(!refused(Some(&shown), TASK).await);
    assert!(refused(Some(&shown), LEAD).await);
    assert!(refused(Some(&shown), SESSIONS).await);
    let lead = OwnServer::Lead("builtin:crew/1/2".to_owned());
    assert!(known.begins(account, HOST, SESSION, Some(&lead)));
    assert!(refused(Some(&shown), TASK).await);
    assert!(!refused(Some(&shown), LEAD).await);
    assert!(refused(Some(&shown), SESSIONS).await);
    assert!(known.begins(account, HOST, SESSION, None));
    assert!(refused(Some(&shown), TASK).await);
    assert!(refused(Some(&shown), LEAD).await);
    assert!(!refused(Some(&shown), SESSIONS).await, "a person's own");
}

/// It is told what its tools are by the same service as Codex's.
#[cfg(feature = "fake")]
#[tokio::test]
async fn a_persons_conversation_reaches_the_tools_for_its_sub_sessions() {
    let fixture = fixture().await;
    let (host, account) = (&fixture.host, fixture.sharing);
    let folder = tempfile::tempdir().unwrap();
    let chats = crate::mcp::codex::tests::chats(folder.path());
    host.bind_chats(&chats);
    let shown = ConversationToken::parse(SHOWN).unwrap();
    let reaches = async |token: Option<&ConversationToken>| {
        let target = host
            .target_of(account, token, SESSIONS, Some("/work"))
            .await;
        target.map(|target| matches!(target, Target::Sessions { .. }))
    };
    let known = host.conversations();
    assert!(known.begins(account, HOST, SESSION, None));
    assert_eq!(reaches(Some(&shown)).await, Ok(true));
    // `agy` in a terminal, and one of the crew's.
    assert!(reaches(None).await.is_err());
    let member = OwnServer::Member("builtin:task/1/2".to_owned());
    assert!(known.begins(account, HOST, SESSION, Some(&member)));
    assert!(reaches(Some(&shown)).await.is_err());
}

/// An account's Linux with the app's plugin, which stands as the test says, one word for each look;
/// the last goes on.
struct Plugged {
    bridge: Arc<AccountBridge>,
    looks: std::sync::Mutex<Vec<Result<AgyPlugin, String>>>,
}

#[async_trait]
impl Tooled for Plugged {
    fn bridge(&self) -> Option<Arc<AccountBridge>> {
        Some(Arc::clone(&self.bridge))
    }

    async fn plugin(&self, folder: &str) -> Result<AgyPlugin, String> {
        assert_eq!(folder, "/work");
        let mut looks = self.looks.lock().unwrap();
        if looks.len() > 1 {
            looks.remove(0)
        } else {
            looks[0].clone()
        }
    }
}

fn opening(account: InstanceId, own: Option<&OwnServer>) -> Opening<'_> {
    Opening {
        account,
        host: HOST,
        session: SESSION,
        folder: Path::new("/work"),
        cwd: "/work",
        own,
    }
}

#[tokio::test]
async fn a_conversation_is_known_before_its_program_starts_and_hears_how_the_plugin_stands() {
    let fixture = fixture().await;
    let (host, account) = (&fixture.host, fixture.sharing);
    let bridge = AccountBridge::new(account);
    start_hub(host, &bridge).await;
    let member = OwnServer::Member("builtin:task/1/2".to_owned());
    let shown = ConversationToken::parse(SHOWN).unwrap();
    let missing = || Ok(AgyPlugin::Missing);
    let given = |plugin_off, lacks_tools| {
        Ok(Given {
            servers: Vec::new(),
            is_plugin_off: plugin_off,
            lacks_tools,
        })
    };
    let slow = || Err("Linux does not answer".to_owned());
    let cases = [
        (vec![Ok(AgyPlugin::On)], given(false, false), true),
        // It was about to be written.
        (
            vec![missing(), Ok(AgyPlugin::On)],
            given(false, false),
            true,
        ),
        (vec![slow(), Ok(AgyPlugin::On)], given(false, false), true),
        (vec![Ok(AgyPlugin::Off)], given(true, false), false),
        (vec![Ok(AgyPlugin::Hidden)], given(true, false), false),
        (vec![missing()], given(true, true), false),
        // Nobody can tell: it is not taken for on.
        (vec![slow()], given(true, true), false),
    ];
    tokio::time::pause();
    for (looks, expected, is_enough) in cases {
        let of_account = {
            let (bridge, looks) = (Arc::clone(&bridge), looks.clone());
            move |_| {
                Some(Arc::new(Plugged {
                    bridge: Arc::clone(&bridge),
                    looks: std::sync::Mutex::new(looks.clone()),
                }) as Arc<dyn Tooled>)
            }
        };
        let tools = Tools::new(Arc::clone(host), Box::new(of_account));
        let persons = tools.given(opening(account, None)).await;
        assert_eq!(persons, expected, "{looks:?}");
        assert_eq!(host.conversations().own(account, &shown), None);

        let crews = tools.given(opening(account, Some(&member))).await;
        let expected = if is_enough { expected } else { Err(NoTools) };
        assert_eq!(crews, expected, "the crew's, {looks:?}");
        let own = host.conversations().own(account, &shown);
        assert_eq!(own.as_ref(), Some(&member));
    }
    // Its servers do not get ready, and it is on all the same.
    let of_account = move |_| {
        Some(Arc::new(Plugged {
            bridge: AccountBridge::new(account),
            looks: std::sync::Mutex::new(vec![Ok(AgyPlugin::On)]),
        }) as Arc<dyn Tooled>)
    };
    let tools = Tools::new(Arc::clone(host), Box::new(of_account));
    let persons = tools.given(opening(account, None)).await;
    assert_eq!(persons, given(false, true));
    let tools = Tools::new(Arc::clone(host), Box::new(|_| None));
    let named = "5ad8eb8c-b467-482f-afa8-e8f375fbdcdb";
    tools.named(account, SESSION, named);
    let known = host.conversations().sessions(account, &shown);
    assert_eq!(known, [SESSION, named]);
    // Nobody waits for an account that is gone.
    let gone = tools.given(opening(account, None)).await;
    assert_eq!(gone, Ok(Given::default()));
}

/// What only a project has is in no plugin, which is for every conversation of the account.
#[tokio::test]
async fn what_only_a_folder_brings_goes_to_the_conversation_itself() {
    let fixture = fixture().await;
    let bridge = AccountBridge::new(fixture.sharing);
    start_hub(&fixture.host, &bridge).await;
    let of_account = move |_| {
        Some(Arc::new(Plugged {
            bridge: Arc::clone(&bridge),
            looks: std::sync::Mutex::new(vec![Ok(AgyPlugin::On)]),
        }) as Arc<dyn Tooled>)
    };
    let tools = Tools::new(Arc::clone(&fixture.host), Box::new(of_account));
    let given = async |folder: &Path| {
        let opening = Opening {
            folder,
            ..opening(fixture.sharing, None)
        };
        tools.given(opening).await.unwrap().servers
    };
    let id = format!("local:{}:local-only", fixture.repo.display());
    let expected = json!([{
        "name": "local-only",
        "command": "/usr/local/libexec/cm/agy-mcp",
        "args": [id],
        "env": [{ "name": "CM_AGY_CHAT", "value": HOST }],
    }]);
    assert_eq!(Value::Array(given(&fixture.repo).await), expected);
    assert_eq!(given(&fixture.home).await, [Value::Null; 0]);
}
