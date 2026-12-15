//! The store's developers: who is one, as `GET /v1/developer/me` and
//! `GET /v1/developer/applications/me` answer, and applying with `POST /v1/developer/applications`.

use hyper::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};
use uuid::Uuid;

use super::failure::Failure;
use super::http::{Call, Reply};
use super::state::State;

pub(super) fn me(state: &State, user_id: &str) -> Result<Reply, Failure> {
    let developer = developer(state, user_id).ok_or_else(|| {
        Failure::new("not_developer", "you are not a developer").with_status(StatusCode::FORBIDDEN)
    })?;
    Reply::json(&developer)
}

pub(super) fn application(state: &State, user_id: &str) -> Result<Reply, Failure> {
    Reply::json(&json!({
        "application": state.applications.get(user_id),
        "developer": developer(state, user_id),
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewApplication {
    display_name: String,
    contact: String,
    portfolio: Option<String>,
    reason: String,
}

/// An application that waits for the staff, unless the member is a developer or waits already.
pub(super) fn apply(state: &mut State, user_id: &str, call: &Call) -> Result<Reply, Failure> {
    let conflict =
        |code: &str, message: &str| Failure::new(code, message).with_status(StatusCode::CONFLICT);
    if state.developers.contains_key(user_id) {
        return Err(conflict("already_developer", "you are a developer already"));
    }
    let waits = state
        .applications
        .get(user_id)
        .is_some_and(|application| application["state"] == "pending");
    if waits {
        return Err(conflict(
            "application_pending",
            "your application waits for the staff",
        ));
    }
    let new: NewApplication = call.json()?;
    let application = json!({
        "id": Uuid::new_v4().to_string(),
        "state": "pending",
        "displayName": new.display_name,
        "contact": new.contact,
        "portfolio": new.portfolio,
        "reason": new.reason,
        "note": null,
        "createdAt": state.now().to_string(),
        "decidedAt": null,
    });
    state.applications.insert(user_id.to_owned(), application);
    self::application(state, user_id)
}

/// The staff make the member a developer shown as `name`, approving what they applied with.
pub(super) fn approve(state: &mut State, user_id: String, name: &str) {
    let now = state.now().to_string();
    if let Some(application) = state.applications.get_mut(&user_id) {
        application["state"] = json!("approved");
        application["decidedAt"] = json!(now);
    }
    state.developers.insert(user_id, name.to_owned());
}

fn developer(state: &State, user_id: &str) -> Option<Value> {
    let name = state.developers.get(user_id)?;
    Some(json!({
        "id": user_id,
        "name": name,
        "tier": "regular",
        "state": "active",
        "quotas": {
            "sourceBytes": 20_971_520,
            "packageBytes": 52_428_800,
            "reviewsPerDay": 7,
            "uploadsAtOnce": 2,
        },
        "profile": { "website": null, "support": null, "privacy": null, "avatar": null },
        "createdAt": "2026-12-01T00:00:00Z",
    }))
}
