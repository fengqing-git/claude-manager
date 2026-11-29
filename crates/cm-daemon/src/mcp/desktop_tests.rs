//! What Claude Desktop gets of the MCP servers is what a session the daemon starts gets: the
//! same `team` and `ssh` decisions and the same pre-approved tools, and the stdio servers the
//! persistent registration gives every session.
#![cfg(unix)]

use std::sync::Arc;

use bytes::Bytes;
use cm_platform::MemoryStore;
use cm_proto::{NewSshServer, SshAuthInput, SshRoute, SshSecret};
use cm_store::TeamSettingsRecord;
use tokio::sync::mpsc;

use super::tests::{FakeLinux, Fixture, fixture};
use super::*;
use crate::events::EventBus;
use crate::feedback::ClaudeReports;
use crate::share_pages::SharePages;
use crate::share_pages::stand_in::StandIn;
use crate::ssh_servers::SshServers;
use crate::team::testing::FakeLinux as FakeHelper;

/// The `--allowedTools` rules of a session `instance`'s main conversation would start with.
async fn session_rules(fixture: &Fixture, instance: InstanceId) -> Vec<&'static str> {
    let bridge = AccountBridge::new(instance);
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher = Arc::new(FakeLinux(programs));
    let writer = tokio::spawn(async move {
        let (_, mut program) = started.recv().await.unwrap();
        while let Some(ToGuest::Data(_)) = program.reads.recv().await {}
        program
            .writes
            .send(Bytes::from_static(
                b"/home/zoe/.cache/cm-mcp/configs/s.json\n",
            ))
            .await
            .unwrap();
    });
    let session = fixture
        .host
        .session_config(
            &bridge,
            launcher.as_ref(),
            &fixture.repo.join("app"),
            "s",
            true,
            crate::mcp::SessionTools::default(),
        )
        .await
        .unwrap();
    writer.await.unwrap();
    session.allowed
}

async fn everything_bound(fixture: &Fixture) -> (tempfile::TempDir, Arc<SshServers>) {
    let ledger = tempfile::tempdir().unwrap();
    fixture.host.bind_feedback(ClaudeReports::new(
        ledger.path().join("claude"),
        EventBus::new(),
    ));
    fixture.host.bind_pages(SharePages::new(
        fixture.store.clone(),
        EventBus::new(),
        Arc::new(StandIn::new(1024)),
    ));
    let (linux, _claudes) = FakeHelper::new();
    fixture.host.bind_team(crate::team::Team::new(
        fixture.store.clone(),
        EventBus::new(),
        fixture.home.join("instances"),
        linux,
        crate::team::testing::computer(&fixture.home),
        Box::new(|| cm_model::Language::En),
    ));
    let servers = SshServers::new(
        fixture.store.clone(),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        fixture.home.join("instances"),
        fixture.home.clone(),
    );
    fixture.host.bind_ssh(Arc::clone(&servers));
    (ledger, servers)
}

async fn lead(fixture: &Fixture, leader: InstanceId, helper: InstanceId, enabled: bool) {
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: leader,
                enabled,
                helpers: vec![helper],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
}

async fn authorize_ssh(servers: &SshServers, accounts: Vec<InstanceId>) {
    servers
        .add(NewSshServer {
            name: "prod".to_owned(),
            host: "127.0.0.1".to_owned(),
            port: 1,
            user: "deploy".to_owned(),
            auth: SshAuthInput::Password {
                password: SshSecret::new("hunter2"),
            },
            route: SshRoute::Direct,
            host_key: None,
            note: String::new(),
            accounts,
        })
        .await
        .unwrap();
}

fn sorted(mut rules: Vec<&'static str>) -> Vec<&'static str> {
    rules.sort_unstable();
    rules
}

#[tokio::test(start_paused = true)]
async fn the_desktop_gets_the_sessions_decisions_and_pre_approvals() {
    let fixture = fixture().await;
    let (_ledger, servers) = everything_bound(&fixture).await;
    let (work, spare) = (fixture.sharing, fixture.lonely);

    // Nothing on: only the built-ins every session has.
    let offer = fixture.host.desktop_offer(work).await.unwrap();
    assert!(!offer.has_team && !offer.has_ssh);
    assert_eq!(
        sorted(offer.allowed.clone()),
        ["mcp__cm-feedback", "mcp__cm-pages"]
    );
    assert_eq!(
        sorted(offer.allowed.clone()),
        sorted(session_rules(&fixture, work).await)
    );

    // Collaboration and an SSH server, and `cm-feedback` turned off for the main account.
    lead(&fixture, work, spare, true).await;
    authorize_ssh(&servers, vec![work]).await;
    fixture
        .host
        .set_enabled(builtin_feedback::ID, work, false)
        .await
        .unwrap();
    let offer = fixture.host.desktop_offer(work).await.unwrap();
    assert!(offer.has_team && offer.has_ssh);
    assert_eq!(
        sorted(offer.allowed.clone()),
        ["mcp__cm-pages", "mcp__ssh", "mcp__team"]
    );
    assert_eq!(
        sorted(offer.allowed.clone()),
        sorted(session_rules(&fixture, work).await),
        "the same list as the CLI's --allowedTools"
    );
    let other = fixture.host.desktop_offer(spare).await.unwrap();
    assert!(
        !other.has_team && !other.has_ssh,
        "neither leads nor has a server"
    );
    assert_eq!(
        sorted(other.allowed.clone()),
        sorted(session_rules(&fixture, spare).await)
    );

    // Collaboration off again.
    lead(&fixture, work, spare, false).await;
    let offer = fixture.host.desktop_offer(work).await.unwrap();
    assert!(!offer.has_team);
    assert!(!offer.allowed.contains(&crate::team::ALLOW_RULE));
}

#[tokio::test(start_paused = true)]
async fn the_chat_tab_gets_the_registered_stdio_servers() {
    let fixture = fixture().await;
    let (_ledger, _servers) = everything_bound(&fixture).await;
    let offer = fixture.host.desktop_offer(fixture.sharing).await.unwrap();
    // `echo` (user scope) and the built-ins; not the HTTP servers, which the Chat tab cannot
    // use, nor the project's own server, which belongs to its folder.
    assert_eq!(
        offer.registered,
        [
            ("cm-feedback".to_owned(), builtin_feedback::ID.to_owned()),
            ("cm-pages".to_owned(), builtin_pages::ID.to_owned()),
            ("echo".to_owned(), "user:echo".to_owned()),
        ]
    );
    fixture
        .host
        .set_enabled("user:echo", fixture.sharing, false)
        .await
        .unwrap();
    let offer = fixture.host.desktop_offer(fixture.sharing).await.unwrap();
    assert!(
        !offer.registered.iter().any(|(name, _)| name == "echo"),
        "turned off for the account"
    );
}
