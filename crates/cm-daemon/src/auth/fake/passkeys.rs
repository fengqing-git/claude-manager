//! The signed-in person's passkeys and linked accounts: `/v1/me/passkeys` (listed, removed,
//! and a one-time page that adds one) and `/v1/me/identities`.

use std::collections::HashMap;

use cm_proto::IdentityProvider;
use jiff::Timestamp;
use serde::Serialize;

use super::FakeAccountServer;
use super::failure::Failure;
use super::http::{Call, Reply};
use super::random;
use super::state::State;

#[derive(Default)]
pub(super) struct Passkeys {
    keys: Vec<Key>,
    identities: Vec<Identity>,
    /// One-time pages by ticket, for the user who asked.
    tickets: HashMap<String, String>,
    added: u32,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Key {
    id: String,
    #[serde(skip)]
    user_id: String,
    name: String,
    created_at: Timestamp,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_used_at: Option<Timestamp>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Identity {
    #[serde(skip)]
    user_id: String,
    provider: IdentityProvider,
    email: String,
    created_at: Timestamp,
}

#[derive(Serialize)]
struct Ticket {
    url: String,
}

impl FakeAccountServer {
    /// A passkey of `email`'s; returns its id. Panics for unknown emails.
    pub fn add_passkey(&self, email: &str, name: &str) -> String {
        let mut state = self.lock();
        let user_id = super::known(&state, email);
        add(&mut state, user_id, name)
    }

    /// The names of `email`'s passkeys, oldest first.
    pub fn passkey_names(&self, email: &str) -> Vec<String> {
        let state = self.lock();
        let Some(user_id) = state.user_id_by_email(email) else {
            return Vec::new();
        };
        state
            .passkeys
            .keys
            .iter()
            .filter(|key| key.user_id == user_id)
            .map(|key| key.name.clone())
            .collect()
    }

    /// `email` signed in with a GitHub or Google account at `provider_email`.
    pub fn link_identity(&self, email: &str, provider: IdentityProvider, provider_email: &str) {
        let mut state = self.lock();
        let user_id = super::known(&state, email);
        let created_at = state.now();
        state.passkeys.identities.push(Identity {
            user_id,
            provider,
            email: provider_email.to_owned(),
            created_at,
        });
    }
}

fn add(state: &mut State, user_id: String, name: &str) -> String {
    let id = format!("pk_{}", uuid::Uuid::new_v4().simple());
    let created_at = state.now();
    state.passkeys.keys.push(Key {
        id: id.clone(),
        user_id,
        name: name.to_owned(),
        created_at,
        last_used_at: None,
    });
    id
}

pub(super) fn list(state: &State, user_id: &str) -> Result<Reply, Failure> {
    let keys: Vec<&Key> = state
        .passkeys
        .keys
        .iter()
        .filter(|key| key.user_id == user_id)
        .collect();
    Reply::json(&keys)
}

pub(super) fn remove(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    let before = state.passkeys.keys.len();
    state
        .passkeys
        .keys
        .retain(|key| !(key.id == id && key.user_id == user_id));
    if state.passkeys.keys.len() == before {
        return Err(Failure::not_found());
    }
    Ok(Reply::Empty)
}

pub(super) fn ticket(state: &mut State, user_id: &str, origin: &str) -> Result<Reply, Failure> {
    let ticket = random::token("");
    state
        .passkeys
        .tickets
        .insert(ticket.clone(), user_id.to_owned());
    Reply::json(&Ticket {
        url: format!("{origin}/passkeys/new?ticket={ticket}"),
    })
}

/// `GET /passkeys/new?ticket=`: the browser's page, which adds a passkey at once.
pub(super) fn page(state: &mut State, call: &Call) -> Result<Reply, Failure> {
    let user_id = call
        .query("ticket")
        .and_then(|ticket| state.passkeys.tickets.remove(&ticket))
        .ok_or_else(|| Failure::invalid("the ticket is unknown or used"))?;
    state.passkeys.added += 1;
    let name = format!("Passkey {}", state.passkeys.added);
    add(state, user_id, &name);
    Ok(Reply::Html {
        body: "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
               <title>Passkey added</title></head><body><p>Passkey added</p></body></html>\n"
            .to_owned(),
        policy: "default-src 'none'".to_owned(),
    })
}

pub(super) fn identities(state: &State, user_id: &str) -> Result<Reply, Failure> {
    let identities: Vec<&Identity> = state
        .passkeys
        .identities
        .iter()
        .filter(|identity| identity.user_id == user_id)
        .collect();
    Reply::json(&identities)
}
