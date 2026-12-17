//! `POST /v1/store/plugins/{slug}/token`: what a plugin shows its own service at the server in
//! the member's place. Each call makes another one, while the store is open.

use hyper::StatusCode;
use jiff::SignedDuration;
use serde_json::json;

use super::failure::Failure;
use super::http::Reply;
use super::random;
use super::state::State;

const LIFETIME: SignedDuration = SignedDuration::from_mins(15);

pub(super) fn issue(state: &State) -> Result<Reply, Failure> {
    if !state.store_open {
        return Err(
            Failure::new("store_closed", "the store is closed").with_status(StatusCode::FORBIDDEN)
        );
    }
    Reply::json(&json!({
        "token": random::token("cmpt_"),
        "expiresAt": super::state::later(state.now(), LIFETIME).to_string(),
    }))
}
