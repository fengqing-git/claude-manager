use super::*;

use cm_model::{BrowserLocalServiceTarget, Environment, InstanceName, Locale, Resources, Timezone};
use cm_platform::MemoryStore;
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;

use crate::browser::local_services::CoreGate;
use crate::children::ChildRegistry;
use crate::mcp::devtools::local_tools_pending::Pending;

pub(in crate::mcp::devtools) struct Fixture {
    _dir: tempfile::TempDir,
    pub(in crate::mcp::devtools) context: Context,
    other: InstanceId,
}

impl Fixture {
    pub(in crate::mcp::devtools) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_in_memory().unwrap();
        let mut create = |name: &str| {
            store
                .create_instance(NewInstanceRecord {
                    id: InstanceId::generate(),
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
                .unwrap()
                .id
        };
        let instance = create("First");
        let other = create("Other");
        let store = StoreHandle::new(store);
        let shutdown = CancellationToken::new();
        let mcp = McpHost::new(
            dir.path().to_owned(),
            store.clone(),
            Arc::new(MemoryStore::new()),
            ChildRegistry::new(dir.path().join("children")),
            dir.path().join("instances"),
        );
        let context = Context {
            instance,
            store: store.clone(),
            mcp,
            services: LocalServices::new(store, shutdown.clone()),
            update: Arc::default(),
            shutdown,
        };
        Self {
            _dir: dir,
            context,
            other,
        }
    }

    pub(in crate::mcp::devtools) async fn permission(&self, server: &'static str, enabled: bool) {
        let _mutation = self.context.mcp.mutation().await;
        let instance = self.context.instance;
        self.context
            .store
            .call(move |store| store.set_mcp_opted_in(server, instance, enabled))
            .await
            .unwrap();
    }

    async fn run(&self, command: Command) -> Result<Value, Fault> {
        self.context
            .execute(command, &CancellationToken::new())
            .await
    }
}

fn set(target: BrowserLocalServiceTarget, enabled: bool) -> Command {
    Command::Set {
        target,
        port: 5173,
        enabled,
    }
}

#[tokio::test]
async fn guest_management_needs_only_current_browser_opt_in_and_never_changes_other_accounts() {
    let fixture = Fixture::new();
    assert_eq!(
        fixture.run(Command::List).await.unwrap_err(),
        Fault::CHROME_DISABLED
    );
    fixture.permission(ID, true).await;
    let added = fixture
        .run(set(BrowserLocalServiceTarget::Guest, true))
        .await
        .unwrap();
    assert_eq!(added["instanceId"], fixture.context.instance.to_string());
    assert_eq!(added["url"], "http://localhost:5173");
    assert_eq!(added["enabled"], true);
    let listed = fixture.run(Command::List).await.unwrap();
    assert_eq!(listed.as_object().unwrap().len(), 1, "{listed}");
    assert_eq!(listed["services"].as_array().unwrap().len(), 1);
    assert!(
        fixture
            .context
            .services
            .list(fixture.other)
            .await
            .unwrap()
            .is_empty()
    );
    fixture
        .run(set(BrowserLocalServiceTarget::Guest, false))
        .await
        .unwrap();
    assert_eq!(
        fixture
            .run(Command::Remove {
                target: BrowserLocalServiceTarget::Guest,
                port: 5173
            })
            .await
            .unwrap(),
        json!({"removed":true})
    );
    assert!(
        fixture
            .context
            .services
            .list(fixture.context.instance)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn this_computers_websites_need_only_the_browser_opt_in() {
    let fixture = Fixture::new();
    fixture.permission(ID, true).await;
    let added = fixture
        .run(set(BrowserLocalServiceTarget::Host, true))
        .await
        .unwrap();
    assert_eq!(added["url"], "http://host.cm.localhost:5173");
    assert_eq!(
        fixture
            .run(Command::Remove {
                target: BrowserLocalServiceTarget::Host,
                port: 5173
            })
            .await
            .unwrap(),
        json!({"removed":true})
    );
    fixture.permission(ID, false).await;
    assert_eq!(
        fixture
            .run(set(BrowserLocalServiceTarget::Host, true))
            .await
            .unwrap_err(),
        Fault::CHROME_DISABLED
    );
    assert!(
        fixture
            .context
            .services
            .list(fixture.other)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn cancellation_while_waiting_for_the_account_lock_does_not_write_a_rule() {
    let fixture = Fixture::new();
    fixture.permission(ID, true).await;
    let held = fixture.context.update.lock().await;
    let cancel = CancellationToken::new();
    let pending = tokio::spawn({
        let context = fixture.context.clone();
        let cancel = cancel.clone();
        async move {
            context
                .execute(set(BrowserLocalServiceTarget::Guest, true), &cancel)
                .await
        }
    });
    cancel.cancel();
    assert_eq!(pending.await.unwrap().unwrap_err(), Fault::CANCELLED);
    drop(held);
    assert!(
        fixture
            .context
            .services
            .list(fixture.context.instance)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn revocation_is_serialized_with_the_registered_core_ack() {
    let fixture = Arc::new(Fixture::new());
    fixture.permission(ID, true).await;
    let mut core = fixture
        .context
        .services
        .prepare_core(
            fixture.context.instance,
            CoreGate::RequestContextV1,
            CancellationToken::new(),
        )
        .await
        .unwrap()
        .unwrap();
    let changing = tokio::spawn({
        let fixture = Arc::clone(&fixture);
        async move {
            fixture
                .run(set(BrowserLocalServiceTarget::Host, true))
                .await
        }
    });
    let update = core.updates.recv().await.unwrap();
    assert_eq!(update.snapshot.host_ports, vec![5173]);
    let revoking = tokio::spawn({
        let fixture = Arc::clone(&fixture);
        async move { fixture.permission(ID, false).await }
    });
    tokio::task::yield_now().await;
    assert!(!revoking.is_finished());
    assert!(!changing.is_finished());
    update.applied.send(true).unwrap();
    changing.await.unwrap().unwrap();
    revoking.await.unwrap();
    assert_eq!(
        fixture
            .run(set(BrowserLocalServiceTarget::Host, false))
            .await
            .unwrap_err(),
        Fault::CHROME_DISABLED
    );
}

#[tokio::test]
async fn started_policy_change_finishes_safely_after_client_cancellation() {
    let fixture = Fixture::new();
    fixture.permission(ID, true).await;
    let mut core = fixture
        .context
        .services
        .prepare_core(
            fixture.context.instance,
            CoreGate::RequestContextV1,
            CancellationToken::new(),
        )
        .await
        .unwrap()
        .unwrap();
    let cancel = CancellationToken::new();
    let pending = tokio::spawn({
        let context = fixture.context.clone();
        let cancel = cancel.clone();
        async move {
            context
                .execute(set(BrowserLocalServiceTarget::Guest, true), &cancel)
                .await
        }
    });
    let update = core.updates.recv().await.unwrap();
    cancel.cancel();
    assert!(!pending.is_finished());
    update.applied.send(true).unwrap();
    pending.await.unwrap().unwrap();
    assert!(
        fixture
            .context
            .services
            .list(fixture.context.instance)
            .await
            .unwrap()[0]
            .enabled
    );
}

#[tokio::test]
async fn pending_limit_and_replay_are_enforced_even_without_a_bound_daemon() {
    let mut pending = Pending::default();
    for id in 1..=8 {
        pending
            .start(
                &json!({"id":id,"method":"list","params":{}}),
                None,
                CancellationToken::new(),
            )
            .unwrap();
    }
    assert!(
        pending
            .start(
                &json!({"id":9,"method":"list","params":{}}),
                None,
                CancellationToken::new()
            )
            .is_err()
    );
    for _ in 0..8 {
        assert_eq!(
            pending.next().await.unwrap()["error"]["code"],
            "unavailable"
        );
    }
    assert!(
        pending
            .start(
                &json!({"id":8,"method":"list","params":{}}),
                None,
                CancellationToken::new()
            )
            .is_err()
    );
}

#[test]
fn unexpected_storage_errors_never_expose_internal_messages() {
    let error = Fault::api(ApiError::internal("secret/path/and.sql"));
    assert_eq!(error, Fault::UNAVAILABLE);
    assert!(!serde_json::to_string(&error).unwrap().contains("secret"));
}

#[path = "local_tools_eof_tests.rs"]
mod eof;
