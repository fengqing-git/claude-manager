use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::{Expected, Kind, Result, ensure, text};

#[derive(Clone)]
pub(super) struct Target {
    pub(super) kind: Kind,
    pub(super) url: String,
    pub(super) reason: String,
    pub(super) frame: String,
    pub(super) parent: String,
    pub(super) session: String,
    stopped: bool,
}

impl Target {
    pub(super) fn verify(&self, snapshot: &Value) -> Result<Value> {
        ensure(
            snapshot["captured"] == true && snapshot["failure"].is_null(),
            "owned frame snapshot did not complete",
        )?;
        let frame = &snapshot["frame_tree"]["frame"];
        let loader = text(&frame["loaderId"], "frame loaderId")?;
        ensure(
            frame["id"] == self.frame
                && frame["parentId"] == self.parent
                && frame["url"] == "chrome-error://chromewebdata/"
                && frame["unreachableUrl"] == self.url,
            "owned frame did not commit the exact requested error document",
        )?;
        Ok(json!({"kind":self.kind,"evidence":"frame_error_document",
            "requested_url":self.url,"requested_reason":self.reason,
            "frame_id":self.frame,"parent_frame_id":self.parent,
            "child_session_id":self.session,"loader_id":loader,
            "committed_url":frame["url"],"unreachable_url":frame["unreachableUrl"],
            "stopped_observed":self.stopped}))
    }
}

pub(super) struct Documents {
    expected: Vec<Expected>,
    parents: BTreeMap<String, String>,
    requests: BTreeMap<String, (String, String)>,
    stopped: BTreeSet<(String, String)>,
}

impl Documents {
    pub(super) fn new(expected: &[Expected]) -> Self {
        Self {
            expected: expected
                .iter()
                .filter(|item| matches!(item.kind, Kind::Iframe | Kind::Form))
                .cloned()
                .collect(),
            parents: BTreeMap::new(),
            requests: BTreeMap::new(),
            stopped: BTreeSet::new(),
        }
    }

    pub(super) fn observe(
        &mut self,
        packet: &Value,
        parent: &str,
        children: &BTreeMap<String, String>,
    ) -> Result<()> {
        let Some(session) = packet["sessionId"].as_str() else {
            return Ok(());
        };
        let params = &packet["params"];
        match packet["method"].as_str() {
            Some("Page.frameAttached") if session == parent => {
                let frame = text(&params["frameId"], "attached frameId")?;
                let parent = text(&params["parentFrameId"], "attached parentFrameId")?;
                ensure(
                    self.parents.len() < 32 && frame != parent,
                    "invalid owned frame relationship",
                )?;
                if let Some(previous) = self.parents.insert(frame.into(), parent.into()) {
                    ensure(previous == parent, "owned frame parent changed")?;
                }
            }
            Some("Page.frameRequestedNavigation") if session == parent => {
                let Some(url) = params["url"].as_str() else {
                    return Ok(());
                };
                if self.expected.iter().any(|item| item.url == url) {
                    let frame = text(&params["frameId"], "requested frameId")?.to_owned();
                    let reason = text(&params["reason"], "navigation reason")?.to_owned();
                    ensure(
                        self.requests.insert(url.into(), (frame, reason)).is_none(),
                        "owned frame URL was requested more than once",
                    )?;
                }
            }
            Some("Page.frameStoppedLoading") if children.contains_key(session) => {
                let frame = text(&params["frameId"], "stopped frameId")?;
                if children.get(session).is_some_and(|target| target == frame) {
                    self.stopped.insert((session.into(), frame.into()));
                }
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn targets(
        &self,
        children: &BTreeMap<String, String>,
        enabled: &BTreeMap<String, u8>,
    ) -> Option<Vec<Target>> {
        let mut result = Vec::new();
        let mut frames = BTreeSet::new();
        for expected in &self.expected {
            let (frame, reason) = self.requests.get(&expected.url)?;
            let wanted = if expected.kind == Kind::Form {
                "formSubmissionPost"
            } else {
                "initialFrameNavigation"
            };
            if reason != wanted || !frames.insert(frame) {
                return None;
            }
            let parent = self.parents.get(frame)?;
            let (session, _) = children.iter().find(|(_, target)| *target == frame)?;
            if enabled.get(session) != Some(&3) {
                return None;
            }
            result.push(Target {
                kind: expected.kind,
                url: expected.url.clone(),
                reason: reason.clone(),
                frame: frame.clone(),
                parent: parent.clone(),
                session: session.clone(),
                stopped: self.stopped.contains(&(session.clone(), frame.clone())),
            });
        }
        Some(result)
    }
}

#[cfg(test)]
#[path = "devtools_acceptance_local_frame_documents_tests.rs"]
mod tests;
