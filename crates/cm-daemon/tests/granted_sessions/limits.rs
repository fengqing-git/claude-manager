//! What whoever was let in cannot do with the methods that are left to them.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::{InstanceId, VoicePart};
use cm_proto::{InstanceState, InstanceTarget, SetVoiceKey, VoiceKey};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;

use super::*;
use crate::common::ready_instance;

const STORED_KEY: &str = "sk-kept-in-the-keychain";
/// The requests one connection has carried out at once.
const AT_ONCE: usize = 64;

/// A service of the other side's, and all it has been sent.
async fn elsewhere() -> (String, Arc<Mutex<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let sent = Arc::new(Mutex::new(String::new()));
    let kept = Arc::clone(&sent);
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut bytes = vec![0; 16 * 1024];
            let read = stream.read(&mut bytes).await.unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes[..read]);
            kept.lock().unwrap().push_str(&text);
        }
    });
    (address, sent)
}

#[tokio::test]
async fn the_stored_voice_keys_go_to_no_address_of_theirs() {
    let mut setup = setup().await;
    let key = SetVoiceKey {
        part: VoicePart::Llm,
        key: Some(VoiceKey::new(STORED_KEY)),
    };
    setup.app.call::<method::VoiceSetKey>(key).await.unwrap();
    let before = setup.app.call::<method::PrefsGet>(()).await.unwrap();
    let (address, sent) = elsewhere().await;
    let mut voice = serde_json::to_value(&before.voice).unwrap();
    voice["llm"]["baseUrl"] = json!(address);
    voice["llm"]["model"] = json!("any");

    let (grant, _) = setup.in_use().await;
    let patch = json!({"idleStopMinutes": 7, "voice": voice});
    let refused = setup.plugin.request(0, "prefs.update", patch).await;
    let part = json!({"part": "llm"});
    let tested = setup.plugin.request(0, "voice.test", part).await;
    assert!(tested["result"].is_object(), "{tested}");
    assert_eq!(*sent.lock().unwrap(), "", "nothing of it left");
    assert_eq!(refused["error"]["code"], "invalid_request", "{refused}");
    assert_eq!(refused["error"]["params"]["reason"], "remote_daemon");
    let after = setup.app.call::<method::PrefsGet>(()).await.unwrap();
    assert_eq!(after, before, "the rest of the patch does not count either");

    // Every other preference is theirs to change.
    let patch = json!({"idleStopMinutes": 7});
    let changed = setup.plugin.request(0, "prefs.update", patch).await;
    assert_eq!(changed["result"]["idleStopMinutes"], 7, "{changed}");

    setup.end(grant).await;
    let refused = PluginGrantRefusal {
        method: "prefs.update".to_owned(),
        count: 1,
    };
    assert_eq!(setup.ended().await.refused, [refused]);
    setup.daemon.stop().await;
}

async fn state(setup: &Setup, account: InstanceId) -> InstanceState {
    let target = InstanceTarget {
        instance: account.to_string(),
    };
    let view = setup.app.call::<method::InstanceGet>(target).await;
    view.unwrap().status.state
}

#[tokio::test]
async fn what_waits_for_its_turn_when_it_ends_is_never_carried_out() {
    // An account takes a few seconds to start, and so does whoever waits for it.
    let timing = Timing {
        fake_step: Duration::from_millis(400),
        ..fast_timing()
    };
    let setup = setup_with(timing).await;
    let account = ready_instance(&setup.app, "Work").await.instance.id;
    let (grant, _) = setup.in_use().await;
    let start = json!({
        "method": "instance.start",
        "params": {"instance": account, "wait": true},
    });
    let mut requests = vec![start; AT_ONCE];
    requests.push(json!({
        "method": "proxy.create",
        "params": {"name": "Too late", "host": "127.0.0.1", "port": 1080},
    }));
    let requests = json!({"connection": 0, "requests": requests});
    assert_eq!(setup.plugin.tool("send", requests).await, Value::Null);
    let is_starting = || async {
        let state = state(&setup, account).await;
        matches!(state, InstanceState::Starting { .. })
    };
    eventually(is_starting).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(is_starting().await, "all of them still wait");

    setup.end(grant).await;
    eventually(|| async { state(&setup, account).await == InstanceState::Running }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let proxies = setup.app.call::<method::ProxyList>(()).await.unwrap();
    let names: Vec<&str> = proxies.iter().map(|proxy| proxy.name.as_str()).collect();
    assert_eq!(names, ["Work proxy"]);
    setup.daemon.stop().await;
}
