//! The registry of held hosts: kept ones coming back and going, and what the hosts say about
//! the conversations they ran.

use serde_json::json;

use super::*;

fn days_ago(days: i64) -> Timestamp {
    Timestamp::now()
        .checked_sub(SignedDuration::from_hours(24 * days))
        .unwrap()
}

fn saved(touched_days_ago: i64) -> Saved {
    let mut saved = Saved::new(
        super::super::limits::new_id(),
        InstanceId::generate(),
        "/Users/someone/app".into(),
        "0.1.41".into(),
        ChatRecord(json!({"v": 1})),
    );
    saved.touched_at = days_ago(touched_days_ago);
    saved.ended_at = Some(saved.touched_at);
    saved
}

#[tokio::test]
async fn kept_hosts_come_back_ended_and_go_two_weeks_after_their_last_use() {
    let dir = tempfile::TempDir::new().unwrap();
    let (data, run) = (dir.path().join("data"), dir.path().join("run"));
    let (old, recent) = (saved(15), saved(13));
    // Its daemon stopped without saying when: it counts from now.
    let unsaid = Saved {
        ended_at: None,
        ..saved(20)
    };
    for kept in [&old, &recent, &unsaid] {
        store::save(&data.join("chats"), kept).unwrap();
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &data,
        &run,
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    hosts.sweep(Timestamp::now()).await;

    let listed = hosts.list(None, |_| true).await;
    let mut ids: Vec<_> = listed.iter().map(|host| host.id.clone()).collect();
    ids.sort();
    let mut expected = vec![recent.id.clone(), unsaid.id.clone()];
    expected.sort();
    assert_eq!(ids, expected);
    let reloaded = store::load_all(&data.join("chats"));
    assert!(reloaded.iter().all(|host| host.saved.ended_at.is_some()));
    assert_eq!(
        listed[0].state,
        cm_proto::ChatHostState::Ended {
            ended_by: ChatHostEndedBy::DaemonRestarted
        }
    );
    assert!(!store::folder(&data.join("chats"), &old.id).exists());

    assert!(
        hosts.list(None, |_| false).await.is_empty(),
        "hosts of deleted accounts go"
    );
    assert!(!store::folder(&data.join("chats"), &recent.id).exists());
}

#[tokio::test]
async fn knows_the_session_a_tab_on_the_apps_engine_runs() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let instance = InstanceId::generate();
    let made = hosts
        .create(
            instance,
            "/Users/someone/app".into(),
            ChatRecord(json!({"v": 1})),
            "0.1.41".into(),
        )
        .await
        .unwrap();
    let host = hosts.get(&made.id, |_| true).await.unwrap();
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    assert_eq!(hosts.app_runs(session), None);
    assert_eq!(
        hosts.unnamed_app_tabs(),
        [instance],
        "starting, it may run any"
    );
    assert_eq!(hosts.last_ran(session).await, None);
    host.lock()
        .turns
        .apply(super::super::turns::Effect::Session(session.to_owned()));
    assert_eq!(
        hosts.app_runs(session),
        Some(instance),
        "whichever account asks for it"
    );
    assert!(hosts.unnamed_app_tabs().is_empty());
    assert_eq!(hosts.last_ran(session).await, Some(instance));
    host.lock().engine = cm_model::ChatEngine::Daemon;
    assert_eq!(
        hosts.app_runs(session),
        None,
        "the daemon runs that one itself"
    );
    host.lock().engine = cm_model::ChatEngine::App;
    hosts.remove(&host).await;
    assert_eq!(hosts.app_runs(session), None, "no longer live");
    assert_eq!(hosts.last_ran(session).await, None);
}

#[tokio::test]
async fn the_newest_host_that_ran_a_conversation_names_its_account() {
    let dir = tempfile::TempDir::new().unwrap();
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let (older, newer) = (InstanceId::generate(), InstanceId::generate());
    for (instance, days) in [(older, 3), (newer, 1)] {
        let mut kept = saved(days);
        kept.instance = instance;
        kept.engine = cm_model::ChatEngine::Daemon;
        kept.chat = Some(cm_proto::chat::ChatRef {
            instance: instance.to_string().parse().unwrap(),
            session: session.into(),
        });
        store::save(&dir.path().join("data").join("chats"), &kept).unwrap();
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    assert_eq!(hosts.last_ran(session).await, Some(newer));
    assert!(
        hosts.unnamed_app_tabs().is_empty(),
        "ended hosts run nothing"
    );
}

#[tokio::test]
async fn knows_the_session_an_apps_claude_was_started_to_take_up() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let instance = InstanceId::generate();
    let made = hosts
        .create(
            instance,
            "/Users/someone/app".into(),
            ChatRecord(json!({"v": 1})),
            "0.1.41".into(),
        )
        .await
        .unwrap();
    let host = hosts.get(&made.id, |_| true).await.unwrap();
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    host.lock().launched = Some(session.to_owned());
    assert_eq!(
        hosts.app_runs(session),
        Some(instance),
        "before its plugin says"
    );
    assert!(
        hosts.unnamed_app_tabs().is_empty(),
        "its account's Linux need not be asked which it takes up"
    );
    assert_eq!(hosts.last_ran(session).await, Some(instance));
    assert!(
        !hosts.app_runs_claude(session),
        "no `claude` starts or runs in it"
    );
    let next = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    host.lock()
        .turns
        .apply(super::super::turns::Effect::Session(next.to_owned()));
    assert!(
        hosts.app_runs(session).is_none() && hosts.app_runs(next) == Some(instance),
        "the plugin's word goes first"
    );
}

#[tokio::test]
async fn finds_the_live_hosts_of_a_conversation_on_either_engine() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let on_app = new_host(&hosts).await.unwrap();
    let on_app = hosts.get(&on_app.id, |_| true).await.unwrap();
    let on_daemon = new_host(&hosts).await.unwrap();
    let on_daemon = hosts.get(&on_daemon.id, |_| true).await.unwrap();
    new_host(&hosts).await.unwrap();
    assert!(hosts.running(session).is_empty());

    on_app.lock().launched = Some(session.to_owned());
    on_daemon
        .adopt(cm_proto::chat::ChatRef {
            instance: on_daemon.instance.to_string().parse().unwrap(),
            session: session.into(),
        })
        .unwrap();
    let running = |hosts: &ChatHosts| {
        let mut ids: Vec<String> = hosts
            .running(session)
            .into_iter()
            .map(|host| host.id.clone())
            .collect();
        ids.sort();
        ids
    };
    let mut both = [on_app.id.clone(), on_daemon.id.clone()];
    both.sort();
    assert_eq!(running(&hosts), both);
    on_daemon.end_for_desktop();
    let left = std::slice::from_ref(&on_app.id);
    assert_eq!(running(&hosts), left, "an ended one is not");
    assert!(on_daemon.lock().is_of(session), "it still says what it ran");
}

async fn new_host(hosts: &ChatHosts) -> Result<ChatHost, ApiError> {
    hosts
        .create(
            InstanceId::generate(),
            "/Users/someone/app".into(),
            ChatRecord(json!({"v": 1})),
            "0.1.41".into(),
        )
        .await
}

#[tokio::test]
async fn only_live_hosts_hold_a_place_and_ended_ones_stay_for_their_tabs() {
    let dir = tempfile::TempDir::new().unwrap();
    let data = dir.path().join("data");
    // As many ended ones as there is room for, kept by an earlier daemon.
    let kept: Vec<Saved> = (0..MAX_CHAT_HOSTS).map(|_| saved(1)).collect();
    for host in &kept {
        store::save(&data.join("chats"), host).unwrap();
    }
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &data,
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    let mut live = Vec::new();
    for _ in 0..MAX_CHAT_HOSTS {
        live.push(new_host(&hosts).await.expect("ended hosts hold no place"));
    }
    let refused = new_host(&hosts).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ChatLimitReached);
    assert_eq!(
        refused.param("limit"),
        Some(MAX_CHAT_HOSTS.to_string().as_str())
    );
    assert_eq!(
        refused.message,
        format!("at most {MAX_CHAT_HOSTS} chats can run at once")
    );
    // Every ended one is still there with its record, for its tab to open and go on from.
    let listed = hosts.list(None, |_| true).await;
    assert_eq!(listed.len(), 2 * MAX_CHAT_HOSTS);
    for ended in &kept {
        let host = listed.iter().find(|host| host.id == ended.id).unwrap();
        assert!(matches!(host.state, cm_proto::ChatHostState::Ended { .. }));
        assert_eq!(host.record, ended.record);
    }
    assert!(store::folder(&data.join("chats"), &kept[0].id).exists());

    // One that ends makes room, and stays too.
    let ending = hosts.get(&live[0].id, |_| true).await.unwrap();
    ending.end_idle(Duration::ZERO);
    assert!(!ending.lock().is_live());
    new_host(&hosts).await.unwrap();
    assert_eq!(
        new_host(&hosts).await.unwrap_err().code,
        ErrorCode::ChatLimitReached
    );
    assert_eq!(
        hosts.list(None, |_| true).await.len(),
        2 * MAX_CHAT_HOSTS + 1
    );
    // What closing a live one's tab does.
    let closed = hosts.get(&live[1].id, |_| true).await.unwrap();
    hosts.remove(&closed).await;
    new_host(&hosts).await.unwrap();
}

#[tokio::test]
async fn the_crews_and_plugins_hosts_take_none_of_the_persons_places() {
    let dir = tempfile::TempDir::new().unwrap();
    let (_preferences, receiver) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &dir.path().join("data"),
        &dir.path().join("run"),
        EventBus::new(),
        receiver,
        Duration::from_secs(60),
    );
    for record in [
        team_owned::member_record("gab123", "oab123", "tab123"),
        ChatRecord(json!({"madeFor": "plugin"})),
    ] {
        hosts
            .create(
                InstanceId::generate(),
                "/Users/someone/app".into(),
                record,
                "0.1.41".into(),
            )
            .await
            .unwrap();
    }
    for _ in 0..MAX_CHAT_HOSTS {
        new_host(&hosts).await.unwrap();
    }
    assert_eq!(
        new_host(&hosts).await.unwrap_err().code,
        ErrorCode::ChatLimitReached
    );
}
