//! A small private-CDP client that keeps every crash or detach event it sees, and a
//! browser-wide monitor that watches target creation and renderer crashes.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Serialize;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::Result;
use crate::browser::devtools::{Connection, Hub};

const KEPT: usize = 64;

#[derive(Debug, Default, Serialize)]
pub(super) struct Events {
    pub(super) targets_created: BTreeMap<String, u64>,
    pub(super) targets_destroyed: u64,
    pub(super) target_crashed: u64,
    pub(super) target_crashed_details: Vec<Value>,
    pub(super) inspector_crashed: u64,
    pub(super) inspector_detached: BTreeMap<String, u64>,
    pub(super) detached_from_target: u64,
}

impl Events {
    pub(super) fn observe(&mut self, message: &Value) {
        let params = &message["params"];
        match message["method"].as_str() {
            Some("Target.targetCreated") => {
                let kind = params["targetInfo"]["type"].as_str().unwrap_or("unknown");
                let kind: String = kind.chars().take(32).collect();
                if self.targets_created.len() < 16 || self.targets_created.contains_key(&kind) {
                    *self.targets_created.entry(kind).or_default() += 1;
                }
            }
            Some("Target.targetDestroyed") => self.targets_destroyed += 1,
            Some("Target.targetCrashed") => {
                self.target_crashed += 1;
                if self.target_crashed_details.len() < KEPT {
                    self.target_crashed_details
                        .push(json!({"status":params["status"],
                        "errorCode":params["errorCode"],"targetId":params["targetId"]}));
                }
            }
            Some("Inspector.targetCrashed") => self.inspector_crashed += 1,
            Some("Inspector.detached") => {
                let reason: String = params["reason"]
                    .as_str()
                    .unwrap_or("unknown")
                    .chars()
                    .take(64)
                    .collect();
                if self.inspector_detached.len() < 16
                    || self.inspector_detached.contains_key(&reason)
                {
                    *self.inspector_detached.entry(reason).or_default() += 1;
                }
            }
            Some("Target.detachedFromTarget") => self.detached_from_target += 1,
            _ => {}
        }
    }

    /// Every event that only a renderer that ended abnormally produces.
    pub(super) fn crashes(&self) -> u64 {
        let gone = self
            .inspector_detached
            .iter()
            .filter(|(reason, _)| reason.contains("Render process gone"))
            .map(|(_, count)| count)
            .sum::<u64>();
        self.target_crashed + self.inspector_crashed + gone
    }
}

pub(super) struct Request {
    pub(super) method: &'static str,
    pub(super) params: Value,
    pub(super) session: Option<String>,
}

pub(super) struct Cdp {
    connection: Connection,
    next: u64,
    pub(super) events: Events,
}

impl Cdp {
    pub(super) fn new(connection: Connection) -> Self {
        Self {
            connection,
            next: 1,
            events: Events::default(),
        }
    }

    pub(super) async fn call(
        &mut self,
        method: &'static str,
        params: Value,
        session: Option<&str>,
        limit: Duration,
    ) -> Result<Value> {
        let request = Request {
            method,
            params,
            session: session.map(str::to_owned),
        };
        self.calls(vec![request], limit)
            .await
            .pop()
            .ok_or_else(|| io::Error::other("no response slot"))?
            .map_err(|error| io::Error::other(format!("{method}: {error}")).into())
    }

    /// Sends every request at once and waits for all responses, in request order.
    pub(super) async fn calls(
        &mut self,
        requests: Vec<Request>,
        limit: Duration,
    ) -> Vec<std::result::Result<Value, String>> {
        let mut results = vec![Err("timed out".to_owned()); requests.len()];
        let mut pending = HashMap::new();
        for (index, request) in requests.into_iter().enumerate() {
            let id = self.next;
            self.next += 1;
            let mut message = json!({"id":id,"method":request.method,"params":request.params});
            if let Some(session) = request.session {
                message["sessionId"] = json!(session);
            }
            match self.connection.send(&message).await {
                Ok(()) => {
                    pending.insert(id, index);
                }
                Err(error) => results[index] = Err(format!("send failed: {error}")),
            }
        }
        let deadline = tokio::time::Instant::now() + limit;
        while !pending.is_empty() {
            let packet =
                match tokio::time::timeout_at(deadline, self.connection.output.recv()).await {
                    Err(_) => break,
                    Ok(None) => {
                        let ending = self
                            .connection
                            .ending()
                            .map_or_else(|| "unknown".to_owned(), |ending| ending.to_string());
                        for index in pending.into_values() {
                            results[index] = Err(format!("private channel ended: {ending}"));
                        }
                        return results;
                    }
                    Ok(Some(packet)) => packet,
                };
            let message = &packet.message;
            let Some(index) = message["id"].as_u64().and_then(|id| pending.remove(&id)) else {
                self.events.observe(message);
                continue;
            };
            results[index] = match message.get("error") {
                Some(error) => Err(error["message"]
                    .as_str()
                    .unwrap_or("protocol error")
                    .chars()
                    .take(240)
                    .collect()),
                None => Ok(message["result"].clone()),
            };
        }
        results
    }
}

/// Watches every target of the browser on its own connection, so a burst of target events
/// never delays the driver's responses.
pub(super) struct Monitor {
    events: Arc<Mutex<Events>>,
    endings: Arc<Mutex<Vec<String>>>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl Monitor {
    pub(super) async fn start(hub: Arc<Hub>) -> Result<Self> {
        let mut first = Cdp::new(hub.connect().await?);
        first
            .call(
                "Target.setDiscoverTargets",
                json!({"discover":true}),
                None,
                Duration::from_secs(15),
            )
            .await?;
        let events = Arc::new(Mutex::new(std::mem::take(&mut first.events)));
        let endings = Arc::new(Mutex::new(Vec::new()));
        let stop = CancellationToken::new();
        let task = tokio::spawn(watch(
            hub,
            first,
            Arc::clone(&events),
            Arc::clone(&endings),
            stop.clone(),
        ));
        Ok(Self {
            events,
            endings,
            stop,
            task,
        })
    }

    pub(super) fn crashes(&self) -> u64 {
        self.events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .crashes()
    }

    pub(super) async fn finish(self) -> Value {
        self.stop.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(5), self.task).await;
        let events = self.events.lock().unwrap_or_else(PoisonError::into_inner);
        json!({"events":*events,"crashes":events.crashes(),
            "connection_endings":*self.endings.lock().unwrap_or_else(PoisonError::into_inner)})
    }
}

async fn watch(
    hub: Arc<Hub>,
    mut cdp: Cdp,
    events: Arc<Mutex<Events>>,
    endings: Arc<Mutex<Vec<String>>>,
    stop: CancellationToken,
) {
    for _ in 0..4 {
        loop {
            let packet = tokio::select! {
                () = stop.cancelled() => return,
                packet = cdp.connection.output.recv() => packet,
            };
            let Some(packet) = packet else { break };
            events
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .observe(&packet.message);
        }
        let ending = cdp
            .connection
            .ending()
            .map_or_else(|| "unknown".to_owned(), |ending| ending.to_string());
        endings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ending);
        tokio::time::sleep(Duration::from_millis(250)).await;
        let reconnected = async {
            let mut next = Cdp::new(hub.connect().await?);
            next.call(
                "Target.setDiscoverTargets",
                json!({"discover":true}),
                None,
                Duration::from_secs(15),
            )
            .await?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(next)
        };
        match reconnected.await {
            Ok(next) => cdp = next,
            Err(_) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_abnormal_renderer_endings_count_as_crashes() {
        let mut events = Events::default();
        for message in [
            json!({"method":"Target.targetCreated","params":{"targetInfo":{"type":"iframe"}}}),
            json!({"method":"Target.targetCreated","params":{"targetInfo":{"type":"iframe"}}}),
            json!({"method":"Inspector.detached","params":{"reason":"target_closed"}}),
            json!({"method":"Target.detachedFromTarget","params":{"sessionId":"s"}}),
        ] {
            events.observe(&message);
        }
        assert_eq!(events.crashes(), 0);
        assert_eq!(events.targets_created["iframe"], 2);
        for message in [
            json!({"method":"Target.targetCrashed","params":{"targetId":"t","status":"crashed","errorCode":133}}),
            json!({"method":"Inspector.targetCrashed","params":{}}),
            json!({"method":"Inspector.detached","params":{"reason":"Render process gone."}}),
        ] {
            events.observe(&message);
        }
        assert_eq!(events.crashes(), 3);
        assert_eq!(events.target_crashed_details[0]["errorCode"], 133);
    }

    #[test]
    fn unbounded_event_names_are_capped() {
        let mut events = Events::default();
        for index in 0..40 {
            events.observe(&json!({"method":"Target.targetCreated",
                "params":{"targetInfo":{"type":format!("kind-{index}-{}", "x".repeat(64))}}}));
        }
        assert_eq!(events.targets_created.len(), 16);
        assert!(events.targets_created.keys().all(|kind| kind.len() <= 32));
    }
}
