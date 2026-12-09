//! The scenarios of `apps/desktop/src/ipc/mock/remoteContract.json` against the real daemon,
//! with a relay and phones in front of the fake account server. The mock background service runs
//! the same file (`remoteContract.test.ts`), so the app sees the same `remote.changed` views in
//! the same order from both.

use std::time::Duration;

use cm_client::EventStream;
use cm_proto::{
    AnswerPairing, ApiError, Event, PairedPhone, PhoneNoticeTarget, RemoteStatus,
    RemovePairedPhone, SetRemoteEnabled, UpdatePairedPhone, method,
};
use cm_remote::DeviceId;
use serde_json::{Value, json};

use super::phone::{self, Phone, Relay};
use super::{Setup, status};

const CONTRACT: &str = include_str!("../../../../apps/desktop/src/ipc/mock/remoteContract.json");
/// How long a step that should change nothing is watched.
const QUIET: Duration = Duration::from_millis(300);

fn name(value: impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn phone_view(phone: &PairedPhone) -> String {
    [
        if phone.is_online { "on" } else { "off" },
        if phone.is_connected { "+used" } else { "" },
        if phone.is_signed_out {
            "+signedOut"
        } else {
            ""
        },
        if phone.can_send { "" } else { "-send" },
        if phone.can_answer { "" } else { "-answer" },
        if phone.can_use_full_access {
            "+full"
        } else {
            ""
        },
    ]
    .concat()
}

/// What the settings and the menu bar show of a status, as the contract writes it.
pub fn view(status: &RemoteStatus) -> Value {
    let state = name(status.link.state);
    let link = match status.link.reason {
        Some(reason) => format!("{state}/{}", name(reason)),
        None => state,
    };
    let pairing = status
        .pairing
        .as_ref()
        .and_then(|pairing| serde_json::to_value(pairing).ok())
        .map(|pairing| pairing["state"].clone());
    json!({
        "enabled": status.is_enabled,
        "link": link,
        "phones": status.phones.iter().map(phone_view).collect::<Vec<_>>(),
        "pairing": pairing.unwrap_or(Value::Null),
        "notices": status.notices.iter().map(|notice| name(notice.kind)).collect::<Vec<_>>(),
    })
}

struct Runner {
    setup: Setup,
    events: EventStream,
    last: Value,
    relay: Option<Relay>,
    qr: String,
    asking: Option<Phone>,
    phones: Vec<Phone>,
    next_device: u8,
}

impl Runner {
    fn relay(&mut self) -> &mut Relay {
        self.relay
            .as_mut()
            .expect("the daemon has a relay socket open")
    }

    fn new_phone(&mut self) -> Phone {
        self.next_device += 1;
        Phone::new(self.next_device)
    }

    /// The socket the daemon opens for a pairing, once it is connected.
    async fn accept(&mut self) {
        if self.relay.is_some() {
            return;
        }
        let upgraded = tokio::time::timeout(super::common::WAIT, self.setup.front.sockets.recv())
            .await
            .expect("the daemon connects")
            .expect("the front runs");
        let mut relay = Relay {
            socket: upgraded.socket,
            computer: DeviceId::parse(&upgraded.device).unwrap(),
        };
        relay.hello().await;
        self.relay = Some(relay);
    }

    async fn run(&mut self, step: &Value) -> Result<Value, ApiError> {
        let current = status(&self.setup.gui).await;
        let first_notice = || PhoneNoticeTarget {
            device: current
                .notices
                .first()
                .map(|notice| notice.device.clone())
                .unwrap_or_default(),
        };
        let first_phone = current
            .phones
            .first()
            .map(|phone| phone.id.clone())
            .unwrap_or_default();
        let output = match step["do"].as_str().unwrap() {
            what @ ("enable" | "disable") => {
                let enabled = what == "enable";
                let status = self
                    .setup
                    .gui
                    .call::<method::RemoteSetEnabled>(SetRemoteEnabled { enabled })
                    .await?;
                serde_json::to_value(status).unwrap()
            }
            "pairBegin" => {
                let qr = self.setup.gui.call::<method::RemotePairBegin>(()).await?;
                self.qr = qr.qr.expose().to_owned();
                self.accept().await;
                Value::Null
            }
            what @ ("phoneScans" | "secondPhoneScans") => {
                let mut phone = self.new_phone();
                let request = phone.scan(&self.qr, &self.setup.front.url());
                self.relay().presence(phone.device, true).await;
                self.relay().deliver(phone.device, &request).await;
                if what == "phoneScans" {
                    // The computer replies at once to the request it takes.
                    let reply = self.relay().next_data().await;
                    phone.read_reply(&reply);
                    self.asking = Some(phone);
                }
                Value::Null
            }
            "phoneWithdraws" => {
                let mut phone = self.asking.take().expect("a phone asked");
                let withdrawal = phone.withdraw();
                self.relay().deliver(phone.device, &withdrawal).await;
                Value::Null
            }
            what @ ("allow" | "decline") => {
                let allow = what == "allow";
                let view = self
                    .setup
                    .gui
                    .call::<method::RemotePairAnswer>(AnswerPairing {
                        allow,
                        can_use_full_access: false,
                    })
                    .await?;
                if allow {
                    let answer = self.relay().next_data().await;
                    let mut phone = self.asking.take().expect("a phone asked");
                    phone.finish_pairing(&answer);
                    self.phones.push(phone);
                }
                serde_json::to_value(view).unwrap()
            }
            "cancel" => {
                self.setup.gui.call::<method::RemotePairCancel>(()).await?;
                Value::Null
            }
            "phoneConnects" => {
                let mut phone = self.phones.pop().expect("a paired phone");
                phone::connect(self.relay(), &mut phone).await;
                self.phones.push(phone);
                Value::Null
            }
            "fullAccess" => {
                let update = UpdatePairedPhone {
                    phone: first_phone,
                    name: None,
                    can_send: None,
                    can_answer: None,
                    can_use_full_access: Some(true),
                    can_start_stop: None,
                    can_use_terminal: None,
                };
                let phone = self
                    .setup
                    .gui
                    .call::<method::RemotePhoneSet>(update)
                    .await?;
                serde_json::to_value(phone).unwrap()
            }
            "newPhone" => {
                let device = self.new_phone().device;
                self.relay().new_phone(device, "Galaxy S25").await;
                Value::Null
            }
            "dismissNotice" => {
                self.setup
                    .gui
                    .call::<method::RemoteNoticeDismiss>(first_notice())
                    .await?;
                Value::Null
            }
            what @ ("signOutsFail" | "signOutsWork") => {
                self.setup.front.recorded().fail_removals = what == "signOutsFail";
                Value::Null
            }
            "signOutNotice" => {
                let removed = self
                    .setup
                    .gui
                    .call::<method::RemotePhoneSignOut>(first_notice())
                    .await?;
                serde_json::to_value(removed).unwrap()
            }
            "removePhone" => {
                let removal = RemovePairedPhone {
                    phone: first_phone,
                    sign_out: step["signOut"].as_bool().unwrap_or(false),
                };
                let removed = self
                    .setup
                    .gui
                    .call::<method::RemotePhoneRemove>(removal)
                    .await?;
                serde_json::to_value(removed).unwrap()
            }
            "signOutMember" => {
                self.setup.gui.call::<method::AuthLogout>(()).await?;
                Value::Null
            }
            other => panic!("the contract has a step this test does not know: {other}"),
        };
        Ok(output)
    }

    /// The views the app saw since the last step, until the step's last one shows.
    async fn seen(&mut self, expected: &[Value]) -> Vec<Value> {
        let wait = if expected.is_empty() {
            QUIET
        } else {
            super::common::WAIT
        };
        let deadline = tokio::time::Instant::now() + wait;
        let mut seen = Vec::new();
        while expected.last() != Some(&self.last) {
            let Ok(Some(event)) = tokio::time::timeout_at(deadline, self.events.next_event()).await
            else {
                break;
            };
            if let Event::RemoteChanged(status) = event {
                let next = view(&status);
                if next != self.last {
                    self.last = next.clone();
                    seen.push(next);
                }
            }
        }
        seen
    }
}

async fn run_scenario(name: &str, steps: &[Value], start: &Value) {
    let setup = super::signed_in().await;
    let events = setup.gui.subscribe(None).await.unwrap();
    let first = view(&status(&setup.gui).await);
    assert_eq!(&first, start, "{name}: where it starts");
    let mut runner = Runner {
        setup,
        events,
        last: first,
        relay: None,
        qr: String::new(),
        asking: None,
        phones: Vec::new(),
        next_device: 0,
    };
    for (index, step) in steps.iter().enumerate() {
        let label = format!("{name} {index}: {}", step["do"]);
        let outcome = runner.run(step).await;
        match (&outcome, step.get("error")) {
            (Ok(_), None) => {}
            (Err(error), Some(code)) => {
                assert_eq!(&json!(error.code), code, "{label}");
                for (key, value) in step["params"].as_object().into_iter().flatten() {
                    assert_eq!(error.param(key), value.as_str(), "{label}: {key}");
                }
            }
            (outcome, wanted) => panic!("{label}: {outcome:?}, wanted {wanted:?}"),
        }
        if let (Ok(output), Some(result)) = (&outcome, step.get("result")) {
            assert_eq!(output, result, "{label}");
        }
        let expected = step["expect"].as_array().unwrap();
        let seen = runner.seen(expected).await;
        assert_eq!(&seen, expected, "{label}");
        // A link that went down closed its socket; the next pairing opens another.
        let link = runner.last["link"].as_str().unwrap_or_default();
        if link.starts_with("idle") || link == "off" {
            runner.relay = None;
        }
    }
}

#[tokio::test]
async fn the_daemon_keeps_the_contract_the_mock_keeps() {
    let contract: Value = serde_json::from_str(CONTRACT).unwrap();
    let scenarios = contract["scenarios"].as_object().unwrap();
    assert!(scenarios.len() >= 3, "{scenarios:?}");
    for (name, steps) in scenarios {
        run_scenario(name, steps.as_array().unwrap(), &contract["start"]).await;
    }
}
