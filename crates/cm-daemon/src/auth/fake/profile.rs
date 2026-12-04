//! The signed-in person: `Me`, the username and the avatar.

use serde_json::{Value, json};
use uuid::Uuid;

use super::failure::Failure;
use super::state::{Avatar, State};
use crate::auth::wire::{Me, UserStatus};

/// The subscription end the server still sends earlier versions of the app.
const LEGACY_EXPIRES_AT: &str = "2100-01-01T00:00:00Z";

pub(super) const MAX_USERNAME: usize = 32;
pub(super) const MAX_AVATAR: usize = 5 * 1024 * 1024;
const AVATAR_TYPES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];

pub(super) fn me(state: &State, user_id: &str) -> Me {
    let user = state.user(user_id).expect("callers pass known users");
    Me {
        id: user.id.clone(),
        email: user.email.clone(),
        username: user.username.clone(),
        avatar_id: user.avatar_id.clone(),
        status: if user.banned {
            UserStatus::Banned
        } else {
            UserStatus::Active
        },
        server_time: state.now(),
        team_browser: user.team_browser,
    }
}

/// `GET /v1/me` as the server answers it: [`me`] with the subscription fields it keeps for
/// earlier versions of the app, which this one must not depend on.
pub(super) fn me_answer(state: &State, user_id: &str) -> Value {
    let mut answer = serde_json::to_value(me(state, user_id)).expect("Me serializes");
    let used = state.user(user_id).map_or(0, |user| user.accounts.len());
    if let Some(object) = answer.as_object_mut() {
        object.insert("plan".into(), Value::Null);
        object.insert("expiresAt".into(), json!(LEGACY_EXPIRES_AT));
        object.insert("accounts".into(), json!({"used": used, "limit": 100_000}));
    }
    answer
}

pub(super) fn rename(state: &mut State, user_id: &str, username: &str) -> Result<Me, Failure> {
    let username = username.trim();
    let length = username.chars().count();
    if length == 0 || length > MAX_USERNAME || username.chars().any(char::is_control) {
        return Err(Failure::invalid("the username must be 1 to 32 characters")
            .with_param("max", MAX_USERNAME));
    }
    if let Some(user) = state.user_mut(user_id) {
        user.username = username.to_owned();
    }
    Ok(me(state, user_id))
}

/// Stores the picture as given, under a new id.
pub(super) fn set_avatar(
    state: &mut State,
    user_id: &str,
    content_type: Option<&str>,
    bytes: &[u8],
) -> Result<Me, Failure> {
    let mime = content_type
        .and_then(|value| value.split(';').next())
        .map(|value| value.trim().to_ascii_lowercase())
        .filter(|mime| AVATAR_TYPES.contains(&mime.as_str()))
        .ok_or_else(|| Failure::new("avatar_invalid", "the picture must be PNG, JPEG or WebP"))?;
    if bytes.is_empty() || bytes.len() > MAX_AVATAR {
        return Err(
            Failure::new("avatar_invalid", "the picture must be at most 5 MB")
                .with_param("maxBytes", MAX_AVATAR),
        );
    }
    let id = Uuid::new_v4().to_string();
    state.avatars.insert(
        id.clone(),
        Avatar {
            user_id: user_id.to_owned(),
            mime,
            bytes: bytes.to_vec(),
        },
    );
    replace_avatar(state, user_id, Some(id));
    Ok(me(state, user_id))
}

pub(super) fn remove_avatar(state: &mut State, user_id: &str) -> Me {
    replace_avatar(state, user_id, None);
    me(state, user_id)
}

/// The picture and its type, for its owner only.
pub(super) fn avatar<'a>(
    state: &'a State,
    user_id: &str,
    avatar_id: &str,
) -> Result<&'a Avatar, Failure> {
    state
        .avatars
        .get(avatar_id)
        .filter(|avatar| avatar.user_id == user_id)
        .ok_or_else(Failure::not_found)
}

fn replace_avatar(state: &mut State, user_id: &str, avatar_id: Option<String>) {
    let Some(user) = state.user_mut(user_id) else {
        return;
    };
    let previous = std::mem::replace(&mut user.avatar_id, avatar_id);
    if let Some(previous) = previous {
        state.avatars.remove(&previous);
    }
}
