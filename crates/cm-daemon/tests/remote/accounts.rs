//! The accounts overview end to end on the simulated runtime: a paired phone reads every
//! account, hears of a usage limit its Claude Code reported (and of its end) as a sealed push,
//! and stops an account only with its own switch and the numbers it showed.

use cm_proto::{InstanceTarget, StartInstance};
use cm_remote::{Message, PushKeyRing, PushMessageKind, Received};
use serde_json::{Value, json};

use super::phone::{self, Phone, Relay};
use super::*;

/// Asks the computer through the phone's session and reads its answer; events in between are
/// set aside.
async fn ask(
    relay: &mut Relay,
    phone: &mut Phone,
    method: &str,
    body: Value,
) -> Result<Value, Value> {
    let request = phone.request(method, &body.to_string());
    relay.deliver(phone.device, &request).await;
    loop {
        let payload = tokio::time::timeout(common::WAIT, relay.next_data())
            .await
            .unwrap_or_else(|_| panic!("{method} was answered"));
        for frame in phone.outgoing() {
            relay.deliver(phone.device, &frame).await;
        }
        if let Some(Received::Message(Message::Response(response))) = phone.receive(&payload) {
            return match response.result {
                Ok(body) => Ok(serde_json::from_slice(&body).unwrap()),
                Err(error) => Err(serde_json::from_str(&error.message).unwrap_or(Value::Null)),
            };
        }
    }
}

async fn overview(relay: &mut Relay, phone: &mut Phone) -> Value {
    ask(relay, phone, "accounts.overview", json!({}))
        .await
        .unwrap()
}

/// The pushes the server took, once there are `count`.
async fn pushes(setup: &Setup, count: usize) -> Vec<Value> {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let pushes = setup.front.recorded().pushes.clone();
        if pushes.len() >= count {
            return pushes;
        }
        assert!(tokio::time::Instant::now() < deadline, "pushes: {pushes:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_phone_reads_the_accounts_hears_of_their_limits_and_stops_one_behind_its_switch() {
    let mut setup = signed_in().await;
    let work = common::ready_instance(&setup.client, "Work")
        .await
        .instance
        .id;
    let (qr, mut relay) = begin(&mut setup).await;
    let mut phone = Phone::new(1);
    let id = pair(&mut setup, &qr, &mut relay, &mut phone).await;
    phone::connect(&mut relay, &mut phone).await;
    let prefs = json!({"language": "zh-Hant-TW", "isDetailed": true,
                       "kinds": ["needsYou", "quotaReached", "quotaRestored"]});
    ask(&mut relay, &mut phone, "push.setPrefs", prefs)
        .await
        .unwrap();

    let first = overview(&mut relay, &mut phone).await;
    let account = &first["accounts"][0];
    assert_eq!(account["name"], "Work");
    assert_eq!(account["run"]["state"]["kind"], "stopped");
    assert_eq!(
        account["quota"]["state"], "unknown",
        "nothing read is no guess"
    );
    assert_eq!(account["proxy"]["name"], "Work proxy");
    assert!(
        first.to_string().find("127.0.0.1").is_none(),
        "no proxy address"
    );

    let data = setup._daemon.paths.data_dir().to_owned();
    cm_daemon::testing::report_usage(
        &data,
        work,
        &[
            ("five_hour", 100.0, Some("2030-01-01T00:00:00Z")),
            ("seven_day", 40.0, Some("2030-01-03T00:00:00Z")),
        ],
    )
    .await
    .unwrap();
    let limited = overview(&mut relay, &mut phone).await;
    let quota = &limited["accounts"][0]["quota"];
    assert_eq!(quota["state"], "limited");
    assert_eq!(quota["window"], "five_hour");
    assert_eq!(quota["until"], "2030-01-01T00:00:00Z");
    assert_eq!(quota["windows"][1]["usedPercent"], 40);
    let reached = pushes(&setup, 1).await;
    let ring = || PushKeyRing::new(phone.push_key.clone().unwrap());
    let message = ring()
        .open_message(reached[0]["payload"].as_str().unwrap())
        .unwrap();
    assert_eq!(message.kind, PushMessageKind::QuotaReached);
    assert_eq!(message.title.text, "Work");
    assert_eq!(message.quota.unwrap().window, "five_hour");
    // The same limit again is not news; its end is, once.
    cm_daemon::testing::report_usage(
        &data,
        work,
        &[("five_hour", 100.0, Some("2030-01-01T00:00:00Z"))],
    )
    .await
    .unwrap();
    cm_daemon::testing::report_usage(
        &data,
        work,
        &[("five_hour", 3.0, Some("2030-01-01T05:00:00Z"))],
    )
    .await
    .unwrap();
    let back = pushes(&setup, 2).await;
    let restored = ring()
        .open_message(back[1]["payload"].as_str().unwrap())
        .unwrap();
    assert_eq!(restored.kind, PushMessageKind::QuotaRestored);
    assert_eq!(restored.collapse_id, message.collapse_id);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(setup.front.recorded().pushes.len(), 2);

    setup
        .client
        .call::<method::InstanceStart>(StartInstance {
            instance: work.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    let running = overview(&mut relay, &mut phone).await;
    assert_eq!(running["accounts"][0]["run"]["state"]["kind"], "running");
    let work_now = running["accounts"][0]["work"].clone();
    let seen = |conversations: &Value, sessions: &Value| {
        json!({"account": work.to_string(),
               "seen": {"conversations": conversations, "sessions": sessions}})
    };
    let shown = seen(&work_now["conversations"], &work_now["sessions"]);
    let refused = ask(&mut relay, &mut phone, "account.stop", shown.clone()).await;
    assert_eq!(
        refused,
        Err(json!({"code": "notAllowed", "params": {"capability": "startStop"}}))
    );
    let start_stop = setup
        .gui
        .call::<method::RemotePhoneSet>(UpdatePairedPhone {
            phone: id.clone(),
            name: None,
            can_send: None,
            can_answer: None,
            can_use_full_access: None,
            can_start_stop: Some(true),
            can_use_terminal: None,
        })
        .await
        .unwrap();
    assert!(start_stop.can_start_stop);
    let other = seen(&json!(7), &work_now["sessions"]);
    let changed = ask(&mut relay, &mut phone, "account.stop", other)
        .await
        .unwrap();
    assert_eq!(changed["kind"], "changed");
    assert_eq!(changed["work"], work_now);
    let stopping = ask(&mut relay, &mut phone, "account.stop", shown)
        .await
        .unwrap();
    assert_eq!(stopping["kind"], "stopping");
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let view = setup
            .client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: work.to_string(),
            })
            .await
            .unwrap();
        if view.status.state == cm_proto::InstanceState::Stopped {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "{:?}", view.status);
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let activity = setup
        .client
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: id,
            limit: None,
        })
        .await
        .unwrap();
    let stops: Vec<_> = activity
        .iter()
        .filter(|entry| entry.action == cm_proto::RemoteAction::StopAccount)
        .map(|entry| (entry.outcome, entry.instance))
        .collect();
    assert_eq!(
        stops,
        [
            (cm_proto::RemoteOutcome::Succeeded, Some(work)),
            (cm_proto::RemoteOutcome::Refused, Some(work)),
            (cm_proto::RemoteOutcome::Refused, Some(work)),
        ]
    );
}
