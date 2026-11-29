#![cfg(unix)]

use std::collections::VecDeque;
use std::path::Path;

use bytes::Bytes;
use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};
use cm_platform::MemoryStore;
use cm_proto::McpTransport;
use cm_store::{NewInstanceRecord, Store};
use futures::future::BoxFuture;
use serde_json::{Value, json};

use super::*;
use crate::children::ChildRegistry;
use crate::mcp::login_env::Environment as LoginEnvironment;
use crate::mcp::pipe::{GuestPipe, ToGuest, testing};
use crate::store_handle::StoreHandle;

struct Fixture {
    dir: tempfile::TempDir,
    store: StoreHandle,
    host: Arc<McpHost>,
    first: InstanceId,
    second: InstanceId,
}

fn account(store: &mut Store, name: &str) -> InstanceId {
    let id = InstanceId::generate();
    store
        .create_instance(NewInstanceRecord {
            id,
            name: InstanceName::parse(name).unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::UNIX_EPOCH,
        })
        .unwrap();
    id
}

fn host(home: &Path, store: StoreHandle) -> Arc<McpHost> {
    McpHost::with_environment(
        home.to_owned(),
        store,
        Arc::new(MemoryStore::new()),
        ChildRegistry::new(home.join("pids")),
        LoginEnvironment::from_pairs([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]),
    )
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open_in_memory().unwrap();
    let first = account(&mut store, "First");
    let second = account(&mut store, "Second");
    let store = StoreHandle::new(store);
    let host = host(dir.path(), store.clone());
    Fixture {
        dir,
        store,
        host,
        first,
        second,
    }
}

fn entry(name: &str, scope: McpVmScope, path: Option<&str>) -> Entry {
    Entry {
        key: vm_protocol::key(scope, path, name),
        name: name.to_owned(),
        scope,
        path: path.map(str::to_owned),
        transport: McpTransport::Stdio {
            command: "vm-tools".to_owned(),
            args: vec!["<stored in VM>".to_owned()],
            env_names: vec!["API_TOKEN".to_owned()],
        },
        enabled: true,
        fingerprint: "a".repeat(64),
        problem: None,
    }
}

fn reply(entries: Vec<Entry>, complete: bool) -> Reply {
    Reply {
        entries,
        complete,
        applied: false,
        files: None,
    }
}

fn wire(entries: Vec<Entry>, applied: bool) -> Value {
    json!({"version":1,"ok":true,"servers":entries,"complete":true,"applied":applied})
}

struct Linux {
    replies: Mutex<VecDeque<Value>>,
    requests: Arc<Mutex<Vec<Value>>>,
}

impl Linux {
    fn new(replies: Vec<Value>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            requests: Arc::default(),
        })
    }
}

impl Launcher for Linux {
    fn launch(&self, argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        assert_eq!(argv, [cm_instance::MCP_ACCOUNT]);
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected helper invocation");
        let requests = Arc::clone(&self.requests);
        let (pipe, mut program) = testing::pipe();
        tokio::spawn(async move {
            let mut bytes = Vec::new();
            while let Some(ToGuest::Data(chunk)) = program.reads.recv().await {
                bytes.extend_from_slice(&chunk);
            }
            requests
                .lock()
                .unwrap()
                .push(serde_json::from_slice(&bytes).unwrap());
            program
                .writes
                .send(Bytes::from(serde_json::to_vec(&reply).unwrap()))
                .await
                .unwrap();
        });
        Box::pin(async move { Ok(pipe) })
    }
}

#[tokio::test]
async fn a_helper_scan_sanitizes_secrets_and_survives_host_recreation() {
    let fixture = fixture();
    let mut command = entry("tools", McpVmScope::User, None);
    if let McpTransport::Stdio { args, .. } = &mut command.transport {
        *args = vec!["fake-private-argument".to_owned()];
    }
    command.problem = Some("fake-private-diagnostic".to_owned());
    let mut web = entry("remote", McpVmScope::User, None);
    web.transport = McpTransport::Http {
        url: "https://fake-user:fake-password@example.com/private/path?token=fake-query#fake-fragment".to_owned(),
        header_names: vec!["Authorization".to_owned()],
    };
    let linux = Linux::new(vec![wire(vec![command, web], false)]);
    fixture
        .host
        .refresh_vm(
            &AccountBridge::new(fixture.first),
            linux.as_ref(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let catalogs = fixture
        .store
        .call(|store| store.vm_mcp_catalogs())
        .await
        .unwrap();
    for secret in [
        "fake-private-argument",
        "fake-private-diagnostic",
        "fake-user",
        "fake-password",
        "fake-query",
        "fake-fragment",
        "/private/path",
    ] {
        assert!(!catalogs[0].snapshot.contains(secret), "cached {secret}");
    }
    let rebuilt = host(fixture.dir.path(), fixture.store.clone());
    let servers = rebuilt.vm_servers().await.unwrap();
    assert_eq!(servers.len(), 2);
    assert!(servers.iter().all(|server| server.route == McpRoute::InVm));
    let remote = servers
        .iter()
        .find(|server| server.name == "remote")
        .unwrap();
    assert!(
        matches!(&remote.transport, McpTransport::Http { url, .. } if url == "https://example.com")
    );
    let cached = rebuilt.vm_cache(fixture.first).await.unwrap();
    assert_eq!(
        cached
            .iter()
            .find(|entry| entry.name == "tools")
            .unwrap()
            .transport,
        McpTransport::Stdio {
            command: "vm-tools".to_owned(),
            args: vec!["<stored in VM>".to_owned()],
            env_names: vec!["API_TOKEN".to_owned()]
        }
    );
}

#[tokio::test]
async fn complete_scans_remove_missing_entries_while_partial_scans_preserve_them() {
    let fixture = fixture();
    let old = entry("old", McpVmScope::User, None);
    let fresh = entry("fresh", McpVmScope::User, None);
    fixture
        .host
        .save_vm_reply(fixture.first, vec![], reply(vec![old.clone()], true), None)
        .await
        .unwrap();
    let partial = fixture
        .host
        .save_vm_reply(
            fixture.first,
            vec![old.clone()],
            reply(vec![fresh.clone()], false),
            None,
        )
        .await
        .unwrap();
    assert_eq!(partial.len(), 2);
    assert!(
        partial
            .iter()
            .find(|entry| entry.name == "old")
            .unwrap()
            .problem
            .is_some()
    );
    assert!(
        partial
            .iter()
            .find(|entry| entry.name == "fresh")
            .unwrap()
            .problem
            .is_none()
    );
    let persisted = fixture.host.vm_cache(fixture.first).await.unwrap();
    assert_eq!(
        persisted
            .iter()
            .find(|entry| entry.name == "old")
            .unwrap()
            .problem
            .as_deref(),
        Some(vm_protocol::STALE)
    );
    let complete = fixture
        .host
        .save_vm_reply(fixture.first, partial, reply(vec![fresh], true), None)
        .await
        .unwrap();
    assert_eq!(complete.len(), 1);
    assert_eq!(complete[0].name, "fresh");
}

#[tokio::test]
async fn entries_a_partial_scan_missed_are_listed_as_stale_and_linux_cannot_claim_that() {
    let fixture = fixture();
    let old = entry("old", McpVmScope::User, None);
    let fresh = entry("fresh", McpVmScope::User, None);
    let mut broken = entry("broken", McpVmScope::User, None);
    broken.problem = Some("unsupportedTransport".to_owned());
    fixture
        .host
        .save_vm_reply(fixture.first, vec![], reply(vec![old.clone()], true), None)
        .await
        .unwrap();
    fixture
        .host
        .save_vm_reply(
            fixture.first,
            vec![old],
            reply(vec![fresh, broken], false),
            None,
        )
        .await
        .unwrap();
    let servers = fixture.host.vm_servers().await.unwrap();
    let listed = |name: &str| servers.iter().find(|server| server.name == name).unwrap();
    assert!(listed("old").is_stale);
    assert_eq!(listed("old").problem.as_deref(), Some(vm_protocol::STALE));
    assert!(!listed("fresh").is_stale);
    assert!(listed("fresh").problem.is_none());
    assert!(!listed("broken").is_stale);
    assert!(listed("broken").problem.is_some());

    let mut claimed = entry("claimed", McpVmScope::User, None);
    claimed.problem = Some(vm_protocol::STALE.to_owned());
    let linux = Linux::new(vec![wire(vec![claimed], false)]);
    fixture
        .host
        .refresh_vm(
            &AccountBridge::new(fixture.second),
            linux.as_ref(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let servers = fixture.host.vm_servers().await.unwrap();
    let claimed = servers
        .iter()
        .find(|server| server.name == "claimed")
        .unwrap();
    assert!(!claimed.is_stale);
    assert!(claimed.problem.is_some());
    assert_ne!(claimed.problem.as_deref(), Some(vm_protocol::STALE));
}

#[tokio::test]
async fn same_named_servers_stay_separate_and_only_the_owner_can_manage_them() {
    let fixture = fixture();
    let own = entry("same-tools", McpVmScope::User, None);
    for instance in [fixture.first, fixture.second] {
        fixture
            .host
            .save_vm_reply(instance, vec![], reply(vec![own.clone()], true), None)
            .await
            .unwrap();
    }
    let servers = fixture.host.vm_servers().await.unwrap();
    assert_eq!(servers.len(), 2);
    assert_ne!(servers[0].id, servers[1].id);
    let error = fixture
        .host
        .set_vm_enabled(&view(fixture.first, &own).id, fixture.second, false)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    assert!(fixture.host.live_vm(fixture.first).is_none());
    assert!(fixture.host.live_vm(fixture.second).is_none());
    let offline = fixture
        .host
        .set_vm_enabled(&view(fixture.first, &own).id, fixture.first, false)
        .await
        .unwrap_err();
    assert_eq!(offline.code, ErrorCode::InstanceNotRunning);
    let offline = fixture
        .host
        .remove_vm(&view(fixture.first, &own).id)
        .await
        .unwrap_err();
    assert_eq!(offline.code, ErrorCode::InstanceNotRunning);
    assert_eq!(fixture.host.vm_servers().await.unwrap().len(), 2);
}

#[tokio::test]
async fn native_names_obey_project_boundaries_and_reserve_disabled_names() {
    let fixture = fixture();
    let mut disabled = entry("disabled", McpVmScope::User, None);
    disabled.enabled = false;
    let entries = vec![
        entry("global", McpVmScope::User, None),
        disabled,
        entry("local", McpVmScope::Local, Some("/work/app")),
        entry("project", McpVmScope::Project, Some("/work/app")),
        entry("root", McpVmScope::Project, Some("/")),
    ];
    fixture
        .host
        .save_vm_reply(fixture.first, vec![], reply(entries, true), None)
        .await
        .unwrap();
    let names = |expected: &[&str]| {
        expected
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(
        fixture
            .host
            .native_vm_names(fixture.first, "/work/app/src", "/work/app")
            .await
            .unwrap(),
        names(&["global", "disabled", "local", "project", "root"])
    );
    assert_eq!(
        fixture
            .host
            .native_vm_names(fixture.first, "/work/app/src", "/work/app/src")
            .await
            .unwrap(),
        names(&["global", "disabled", "project", "root"])
    );
    assert_eq!(
        fixture
            .host
            .native_vm_names(fixture.first, "/work/apple", "/work/apple")
            .await
            .unwrap(),
        names(&["global", "disabled", "root"])
    );
    assert!(
        fixture
            .host
            .native_vm_names(fixture.second, "/work/app", "/work/app")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn dropping_an_old_binding_keeps_the_new_generation_live() {
    let fixture = fixture();
    let old_cancel = CancellationToken::new();
    let new_cancel = CancellationToken::new();
    let old = fixture.host.bind_vm(
        AccountBridge::new(fixture.first),
        Linux::new(vec![]),
        old_cancel.clone(),
    );
    let new = fixture.host.bind_vm(
        AccountBridge::new(fixture.first),
        Linux::new(vec![]),
        new_cancel.clone(),
    );
    assert!(old_cancel.is_cancelled());
    drop(old);
    assert!(fixture.host.live_vm(fixture.first).is_some());
    assert!(!new_cancel.is_cancelled());
    drop(new);
    assert!(fixture.host.live_vm(fixture.first).is_none());
    assert!(new_cancel.is_cancelled());
}

#[tokio::test]
async fn controls_use_the_cached_fingerprint_and_only_delete_the_source_entry() {
    let fixture = fixture();
    let original = entry("tools", McpVmScope::User, None);
    let mut disabled = original.clone();
    disabled.enabled = false;
    disabled.fingerprint = "b".repeat(64);
    for instance in [fixture.first, fixture.second] {
        fixture
            .host
            .save_vm_reply(instance, vec![], reply(vec![original.clone()], true), None)
            .await
            .unwrap();
    }
    let linux = Linux::new(vec![wire(vec![disabled.clone()], true), wire(vec![], true)]);
    let _binding = fixture.host.bind_vm(
        AccountBridge::new(fixture.first),
        linux.clone(),
        CancellationToken::new(),
    );
    let id = view(fixture.first, &original).id;
    let changed = fixture
        .host
        .set_vm_enabled(&id, fixture.first, false)
        .await
        .unwrap();
    assert_eq!(changed.disabled_for, [fixture.first]);
    fixture.host.remove_vm(&id).await.unwrap();
    {
        let requests = linux.requests.lock().unwrap();
        assert_eq!(requests[0]["operation"], "setEnabled");
        assert_eq!(requests[0]["fingerprint"], original.fingerprint);
        assert_eq!(
            requests[0]["target"],
            json!({"scope":"user","path":null,"name":"tools"})
        );
        assert_eq!(requests[1]["operation"], "remove");
        assert_eq!(requests[1]["fingerprint"], disabled.fingerprint);
    }
    let servers = fixture.host.vm_servers().await.unwrap();
    assert_eq!(servers.len(), 1);
    assert!(
        matches!(servers[0].source, McpSource::Vm { instance, .. } if instance == fixture.second)
    );
}

#[tokio::test]
async fn a_compare_and_swap_conflict_refreshes_cache_before_reporting_busy() {
    let fixture = fixture();
    let old = entry("tools", McpVmScope::User, None);
    let mut new = old.clone();
    new.fingerprint = "c".repeat(64);
    new.enabled = false;
    fixture
        .host
        .save_vm_reply(fixture.first, vec![], reply(vec![old.clone()], true), None)
        .await
        .unwrap();
    let linux = Linux::new(vec![
        json!({"version":1,"ok":false,"error":"changed"}),
        wire(vec![new.clone()], false),
    ]);
    let _binding = fixture.host.bind_vm(
        AccountBridge::new(fixture.first),
        linux.clone(),
        CancellationToken::new(),
    );
    let error = fixture
        .host
        .set_vm_enabled(&view(fixture.first, &old).id, fixture.first, false)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Busy);
    let cache = fixture.host.vm_cache(fixture.first).await.unwrap();
    assert_eq!(cache[0].fingerprint, new.fingerprint);
    assert!(!cache[0].enabled);
    let requests = linux.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1]["operation"], "scan");
}

#[tokio::test]
async fn vm_metadata_never_becomes_a_host_execution_or_network_target() {
    let fixture = fixture();
    let own = entry("tools", McpVmScope::User, None);
    fixture
        .host
        .save_vm_reply(fixture.first, vec![], reply(vec![own.clone()], true), None)
        .await
        .unwrap();
    let id = view(fixture.first, &own).id;
    for instance in [fixture.first, fixture.second] {
        for cwd in [Some("/home/claude"), None] {
            assert!(fixture.host.target(instance, &id, cwd).await.is_err());
        }
    }
    assert!(
        fixture
            .host
            .load(true)
            .await
            .unwrap()
            .catalog
            .servers
            .iter()
            .all(
                |server| server.scope == crate::mcp::discovery::Scope::BuiltIn
                    && server.id == crate::mcp::devtools::ID
            )
    );
}

#[tokio::test]
async fn invalid_helper_replies_cannot_replace_last_known_metadata() {
    let fixture = fixture();
    let valid = entry("tools", McpVmScope::User, None);
    fixture
        .host
        .save_vm_reply(
            fixture.first,
            vec![],
            reply(vec![valid.clone()], true),
            None,
        )
        .await
        .unwrap();
    let mut wrong_key = valid.clone();
    wrong_key.key = "b".repeat(64);
    let linux = Linux::new(vec![
        wire(vec![valid.clone(), valid], false),
        wire(vec![wrong_key], false),
        json!({"version":2,"ok":true,"servers":[],"complete":true}),
    ]);
    for _ in 0..3 {
        assert!(
            fixture
                .host
                .refresh_vm(
                    &AccountBridge::new(fixture.first),
                    linux.as_ref(),
                    &CancellationToken::new()
                )
                .await
                .is_err()
        );
        let cache = fixture.host.vm_cache(fixture.first).await.unwrap();
        assert_eq!(cache.len(), 1);
        assert_eq!(cache[0].name, "tools");
    }
}

#[test]
fn malformed_cached_identity_and_project_paths_fail_closed() {
    assert!(cached("not JSON").is_empty());
    for path in [
        "relative",
        "/work/../other",
        "/work//app",
        "/work/app/",
        "/work\n/app",
    ] {
        let invalid = entry("tools", McpVmScope::Project, Some(path));
        assert!(cached(&serde_json::to_string(&[invalid]).unwrap()).is_empty());
    }
    let mut invalid = entry("tools", McpVmScope::User, None);
    invalid.fingerprint = "not-a-fingerprint".to_owned();
    assert!(cached(&serde_json::to_string(&[invalid]).unwrap()).is_empty());
}
