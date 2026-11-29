use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::documents::{Documents, Target};
use super::{Expected, Result, ensure, text};

pub(super) struct Frames {
    parent: String,
    urls: BTreeSet<String>,
    children: BTreeMap<String, String>,
    requests: BTreeSet<(String, String)>,
    pending: BTreeMap<u32, (String, &'static str, String)>,
    enabled: BTreeMap<String, u8>,
    resumed: BTreeSet<String>,
    resume_sent: BTreeSet<String>,
    detached: BTreeSet<String>,
    closing: bool,
    pause_owned_children: bool,
    next: u32,
    events: Vec<Value>,
    documents: Documents,
}

impl Frames {
    pub(super) fn new(parent: &str, expected: &[Expected], first_id: u32) -> Self {
        Self {
            parent: parent.into(),
            urls: expected.iter().map(|item| item.url.clone()).collect(),
            children: BTreeMap::new(),
            requests: BTreeSet::new(),
            pending: BTreeMap::new(),
            enabled: BTreeMap::new(),
            resumed: BTreeSet::new(),
            resume_sent: BTreeSet::new(),
            detached: BTreeSet::new(),
            closing: false,
            pause_owned_children: true,
            next: first_id,
            events: Vec::new(),
            documents: Documents::new(expected),
        }
    }

    pub(super) fn observing(parent: &str, expected: &[Expected], first_id: u32) -> Self {
        Self {
            pause_owned_children: false,
            ..Self::new(parent, expected, first_id)
        }
    }

    fn record(&mut self, value: Value) -> Result<()> {
        ensure(
            self.events.len() < 64,
            "frame observations exceeded their bound",
        )?;
        self.events.push(value);
        Ok(())
    }

    pub(super) fn feed(&mut self, packet: &Value) -> Result<Vec<Value>> {
        if let Some(id) = packet["id"].as_u64().and_then(|id| u32::try_from(id).ok())
            && let Some((session, method, child)) = self.pending.remove(&id)
        {
            let valid = packet["sessionId"] == session
                && packet.get("error").is_none()
                && packet["result"].is_object();
            self.record(json!({"method":method,"session_id":session,"reply_id":id,
                "successful":valid}))?;
            ensure(valid, "owned iframe diagnostic domain enable failed")?;
            match method {
                "Page.enable" => *self.enabled.entry(child.clone()).or_default() |= 1,
                "Network.enable" => *self.enabled.entry(child.clone()).or_default() |= 2,
                "Runtime.runIfWaitingForDebugger" => {
                    self.resumed.insert(child.clone());
                }
                "Target.detachFromTarget" => {
                    self.detached.insert(child.clone());
                }
                _ => {}
            }
            if self.pause_owned_children
                && !self.closing
                && self.enabled.get(&child) == Some(&3)
                && self.resume_sent.insert(child.clone())
            {
                return Ok(vec![
                    self.command(&child, "Runtime.runIfWaitingForDebugger")?,
                ]);
            }
            return Ok(Vec::new());
        }
        let Some(session) = packet["sessionId"].as_str() else {
            return Ok(Vec::new());
        };
        if session != self.parent && !self.children.contains_key(session) {
            return Ok(Vec::new());
        }
        let method = packet["method"].as_str().unwrap_or("");
        let params = &packet["params"];
        if method == "Target.attachedToTarget" && session == self.parent {
            if params["targetInfo"]["type"] != "iframe" {
                return Ok(Vec::new());
            }
            let child = text(&params["sessionId"], "child sessionId")?.to_owned();
            let target = text(&params["targetInfo"]["targetId"], "child targetId")?.to_owned();
            let url = params["targetInfo"]["url"]
                .as_str()
                .ok_or("iframe target URL is missing")?;
            let owned_url = self.urls.contains(url);
            ensure(
                owned_url || matches!(url, "" | "about:blank"),
                "unexpected iframe URL in the isolated fixture",
            )?;
            ensure(
                child != self.parent
                    && self.children.len() < 8
                    && !self.children.contains_key(&child)
                    && !self.children.values().any(|value| value == &target)
                    && params["waitingForDebugger"] == self.pause_owned_children,
                "duplicate or excessive iframe attachment",
            )?;
            self.children.insert(child.clone(), target.clone());
            self.record(json!({"method":method,"parent_session_id":session,
                "session_id":child,"target_id":target,"owned_url":owned_url,
                "waiting_for_debugger":params["waitingForDebugger"].as_bool()}))?;
            let mut commands = Vec::new();
            for domain in ["Page.enable", "Network.enable"] {
                commands.push(self.command(&child, domain)?);
            }
            return Ok(commands);
        }
        if method == "Target.detachedFromTarget" {
            if let Some(child) = params["sessionId"].as_str()
                && self.children.contains_key(child)
            {
                self.detached.insert(child.into());
                self.record(json!({"method":method,"session_id":child}))?;
            }
            return Ok(Vec::new());
        }
        let page_event = matches!(
            method,
            "Page.frameAttached"
                | "Page.frameDetached"
                | "Page.frameRequestedNavigation"
                | "Page.frameStartedNavigating"
                | "Page.frameNavigated"
                | "Page.frameStoppedLoading"
        );
        self.documents
            .observe(packet, &self.parent, &self.children)?;
        let request = params["requestId"].as_str();
        let url = [
            ("url", &params["url"]),
            ("request.url", &params["request"]["url"]),
            ("frame.url", &params["frame"]["url"]),
            ("frame.unreachableUrl", &params["frame"]["unreachableUrl"]),
        ]
        .into_iter()
        .filter_map(|(field, value)| value.as_str().map(|value| (field, value)))
        .find(|(_, url)| self.urls.contains(*url));
        if method == "Network.requestWillBeSent"
            && url.is_some()
            && let Some(request) = request
        {
            ensure(
                self.requests.len() < 16,
                "iframe request observations exceeded their bound",
            )?;
            ensure(
                !request.is_empty() && request.len() <= 512,
                "invalid iframe request ID",
            )?;
            self.requests.insert((session.into(), request.into()));
        }
        let owned_request =
            request.is_some_and(|id| self.requests.contains(&(session.into(), id.into())));
        if !page_event && !owned_request {
            return Ok(Vec::new());
        }
        let mut event =
            json!({"method":method,"session_id":session,"child_session":session!=self.parent});
        for (key, value) in [
            (
                "frame_id",
                params.get("frameId").or_else(|| params["frame"].get("id")),
            ),
            (
                "parent_frame_id",
                params
                    .get("parentFrameId")
                    .or_else(|| params["frame"].get("parentId")),
            ),
            ("request_id", params.get("requestId")),
        ] {
            if let Some(value) = value
                .and_then(Value::as_str)
                .filter(|value| value.len() <= 512)
            {
                event[key] = value.into();
            }
        }
        if let Some((field, url)) = url {
            event["owned_url"] = url.into();
            event["owned_url_field"] = field.into();
        }
        if method == "Page.frameNavigated" {
            event["committed_url_class"] = match params["frame"]["url"].as_str() {
                Some("chrome-error://chromewebdata/") => "opaque_error",
                Some("about:blank") => "about_blank",
                Some(url) if self.urls.contains(url) => "owned",
                Some(_) => "other",
                None => "missing",
            }
            .into();
        }
        for key in [
            "reason",
            "type",
            "navigationType",
            "disposition",
            "blockedReason",
            "errorText",
        ] {
            if let Some(value) = params[key].as_str().filter(|value| value.len() <= 128) {
                event[key] = value.into();
            }
        }
        if let Some(value) = params["canceled"].as_bool() {
            event["canceled"] = value.into();
        }
        self.record(event)?;
        Ok(Vec::new())
    }

    pub(super) fn report(&self) -> Value {
        json!({"events":self.events,"child_sessions":self.children,
            "resumed_sessions":self.resumed,"detached_sessions":self.detached,
            "pending_domain_replies":self.pending.len(),"diagnostic_only":true,
            "wait_for_debugger_on_start":self.pause_owned_children})
    }

    pub(super) fn owns(&self, session: &str) -> bool {
        session == self.parent || self.children.contains_key(session)
    }

    pub(super) fn ready(&self) -> bool {
        self.pending.is_empty()
            && (!self.pause_owned_children
                || self
                    .children
                    .keys()
                    .all(|child| self.resumed.contains(child) || self.detached.contains(child)))
    }

    pub(super) fn document_targets(&self) -> Option<Vec<Target>> {
        self.documents.targets(&self.children, &self.enabled)
    }

    pub(super) fn next_id(&mut self) -> Result<u32> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or("iframe command IDs exhausted")?;
        Ok(id)
    }

    fn command(&mut self, child: &str, method: &'static str) -> Result<Value> {
        let id = self.next;
        self.next = id.checked_add(1).ok_or("iframe command IDs exhausted")?;
        let session = if method == "Target.detachFromTarget" {
            &self.parent
        } else {
            child
        };
        let params = if method == "Target.detachFromTarget" {
            json!({"sessionId":child})
        } else {
            json!({})
        };
        self.pending
            .insert(id, (session.into(), method, child.into()));
        Ok(json!({"id":id,"sessionId":session,"method":method,"params":params}))
    }
}

#[path = "devtools_acceptance_local_request_events_frames_cleanup.rs"]
mod cleanup;

#[cfg(test)]
#[path = "devtools_acceptance_local_request_events_frames_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "devtools_acceptance_local_request_events_frames_cleanup_tests.rs"]
mod cleanup_tests;
