//! Signing in: email codes, registering, logging in, and sessions whose refresh tokens
//! rotate. Tokens are kept only as digests.

use cm_proto::AuthPurpose;
use jiff::SignedDuration;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use super::failure::Failure;
use super::profile;
use super::random;
use super::state::{AccessToken, EmailCode, Purpose, Session, State, User, later, normalize_email};
use crate::auth::wire::{
    AuthResult, CodeRequest, Device, LoginRequest, RefreshRequest, RegisterRequest,
};

const CODE_TTL: SignedDuration = SignedDuration::from_mins(10);
const CODE_TRIES: u32 = 5;
const SESSION_IDLE: SignedDuration = SignedDuration::from_hours(24 * 60);
/// How long a session's own device may bring back a refresh token rotated away (the server's
/// `REFRESH_RETRY_SECONDS`).
const REFRESH_RETRY: SignedDuration = SignedDuration::from_mins(5);
const MAX_EMAIL: usize = 254;
const MAX_DEVICE_FIELD: usize = 256;

/// Who a valid access token belongs to.
pub(super) struct Caller {
    pub(super) user_id: String,
    pub(super) session_id: String,
}

pub(super) fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

/// How `POST /v1/auth/code` treats the Turnstile token.
#[derive(Debug, Clone, Copy)]
pub(super) struct Check {
    /// Off when the options say so; then any token, empty included, is fine.
    pub(super) is_required: bool,
    /// Whether a non-empty token passes.
    pub(super) is_token_accepted: bool,
}

pub(super) fn send_code(
    state: &mut State,
    request: &CodeRequest,
    check: Check,
) -> Result<(), Failure> {
    let email = checked_email(&request.email)?;
    if check.is_required && (request.turnstile_token.trim().is_empty() || !check.is_token_accepted)
    {
        return Err(Failure::new(
            "turnstile_failed",
            "the Turnstile check failed",
        ));
    }
    match (request.purpose, state.user_by_email(&email)) {
        (AuthPurpose::Register, Some(_)) => {
            return Err(Failure::new("email_taken", "the email is registered"));
        }
        (AuthPurpose::Login, None) => {
            return Err(Failure::new(
                "email_not_registered",
                "the email is not registered",
            ));
        }
        (AuthPurpose::Login, Some(user)) if user.banned => return Err(banned()),
        _ => {}
    }
    let code = EmailCode {
        code: random::text(random::DIGITS, 6),
        issued_at: state.now(),
        failures: 0,
    };
    state.codes.insert((request.purpose.into(), email), code);
    Ok(())
}

pub(super) fn register(
    state: &mut State,
    request: &RegisterRequest,
) -> Result<AuthResult, Failure> {
    let email = checked_email(&request.email)?;
    check_device(&request.device)?;
    if state.user_by_email(&email).is_some() {
        return Err(Failure::new("email_taken", "the email is registered"));
    }
    check_code(state, Purpose::Register, &email, &request.code)?;
    state.codes.remove(&(Purpose::Register, email.clone()));
    let user_id = Uuid::new_v4().to_string();
    state.users.push(User {
        id: user_id.clone(),
        username: default_username(&email),
        email,
        avatar_id: None,
        banned: false,
        team_browser: false,
        accounts: Vec::new(),
    });
    Ok(start_session(state, &user_id, &request.device.id))
}

pub(super) fn login(state: &mut State, request: &LoginRequest) -> Result<AuthResult, Failure> {
    let email = checked_email(&request.email)?;
    check_device(&request.device)?;
    let user = state
        .user_by_email(&email)
        .ok_or_else(|| Failure::new("email_not_registered", "the email is not registered"))?;
    if user.banned {
        return Err(banned());
    }
    let user_id = user.id.clone();
    check_code(state, Purpose::Login, &email, &request.code)?;
    state.codes.remove(&(Purpose::Login, email));
    Ok(start_session(state, &user_id, &request.device.id))
}

/// Rotates the refresh token. A token that was already rotated away revokes the session,
/// unless its own device brings it back within [`REFRESH_RETRY`] of its rotation: the answer
/// was lost, so the session rotates again and the token it never received retires too.
pub(super) fn refresh(state: &mut State, request: &RefreshRequest) -> Result<AuthResult, Failure> {
    check_device(&request.device)?;
    let presented = digest(&request.refresh_token);
    let session_id = state
        .refresh_tokens
        .get(&presented)
        .cloned()
        .ok_or_else(Failure::unauthorized)?;
    let now = state.now();
    let user_id = state
        .sessions
        .get(&session_id)
        .map(|session| session.user_id.clone())
        .ok_or_else(Failure::unauthorized)?;
    if state.user(&user_id).is_none_or(|user| user.banned) {
        return Err(banned());
    }
    let session = state
        .sessions
        .get_mut(&session_id)
        .ok_or_else(Failure::unauthorized)?;
    if session.revoked {
        return Err(revoked(session.revoke_reason));
    }
    if session.refresh != presented {
        let is_retry = session.device == request.device.id.trim()
            && session
                .retired
                .get(&presented)
                .is_some_and(|rotated| now <= later(*rotated, REFRESH_RETRY));
        if !is_retry {
            session.revoke("refresh_reuse");
            return Err(revoked(session.revoke_reason));
        }
    }
    if later(session.last_used, SESSION_IDLE) <= now {
        session.revoke("expired");
        return Err(Failure::unauthorized());
    }
    let refresh_token = random::token("cmr_");
    let replaced = std::mem::replace(&mut session.refresh, digest(&refresh_token));
    session.retired.insert(replaced, now);
    session.last_used = now;
    state
        .refresh_tokens
        .insert(digest(&refresh_token), session_id.clone());
    Ok(tokens(state, &user_id, &session_id, refresh_token))
}

pub(super) fn logout(state: &mut State, caller: &Caller) {
    if let Some(session) = state.sessions.get_mut(&caller.session_id) {
        session.revoke("logout");
    }
}

/// The caller behind `Authorization: Bearer <token>`.
pub(super) fn authenticate(state: &State, token: Option<&str>) -> Result<Caller, Failure> {
    let token = token.ok_or_else(Failure::unauthorized)?;
    let access = state
        .access_tokens
        .get(&digest(token))
        .ok_or_else(Failure::unauthorized)?;
    let session = state
        .sessions
        .get(&access.session_id)
        .ok_or_else(Failure::unauthorized)?;
    if state.user(&session.user_id).is_none_or(|user| user.banned) {
        return Err(banned());
    }
    if session.revoked || access.expires_at <= state.now() {
        return Err(Failure::unauthorized());
    }
    Ok(Caller {
        user_id: session.user_id.clone(),
        session_id: access.session_id.clone(),
    })
}

pub(super) fn start_session(state: &mut State, user_id: &str, device: &str) -> AuthResult {
    let session_id = Uuid::new_v4().to_string();
    let refresh_token = random::token("cmr_");
    state
        .refresh_tokens
        .insert(digest(&refresh_token), session_id.clone());
    state.sessions.insert(
        session_id.clone(),
        Session {
            user_id: user_id.to_owned(),
            device: device.trim().to_owned(),
            refresh: digest(&refresh_token),
            retired: std::collections::HashMap::new(),
            last_used: state.now(),
            revoked: false,
            revoke_reason: None,
        },
    );
    tokens(state, user_id, &session_id, refresh_token)
}

fn tokens(state: &mut State, user_id: &str, session_id: &str, refresh_token: String) -> AuthResult {
    let access_token = random::token("cma_");
    let access_expires_at = later(state.now(), state.access_ttl);
    state.access_tokens.insert(
        digest(&access_token),
        AccessToken {
            session_id: session_id.to_owned(),
            expires_at: access_expires_at,
        },
    );
    AuthResult {
        access_token,
        access_expires_at,
        refresh_token,
        me: profile::me(state, user_id),
    }
}

fn check_code(state: &mut State, purpose: Purpose, email: &str, code: &str) -> Result<(), Failure> {
    let now = state.now();
    let key = (purpose, email.to_owned());
    let expired = || Failure::new("email_code_expired", "the code has expired");
    let entry = state.codes.get_mut(&key).ok_or_else(expired)?;
    if later(entry.issued_at, CODE_TTL) <= now {
        state.codes.remove(&key);
        return Err(expired());
    }
    if entry.code == code.trim() {
        return Ok(());
    }
    entry.failures += 1;
    if entry.failures >= CODE_TRIES {
        state.codes.remove(&key);
    }
    Err(Failure::new("email_code_invalid", "the code is wrong"))
}

pub(super) fn checked_email(email: &str) -> Result<String, Failure> {
    let email = normalize_email(email);
    let valid = email.len() <= MAX_EMAIL
        && !email
            .chars()
            .any(|character| character.is_whitespace() || character.is_control())
        && email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.contains('@')
        });
    if valid {
        Ok(email)
    } else {
        Err(Failure::invalid("the email address is not valid"))
    }
}

pub(super) fn check_device(device: &Device) -> Result<(), Failure> {
    let fields = [&device.id, &device.name, &device.os, &device.app_version];
    if device.id.trim().is_empty()
        || fields
            .iter()
            .any(|field| field.len() > MAX_DEVICE_FIELD || field.chars().any(char::is_control))
    {
        return Err(Failure::invalid("the device is not valid"));
    }
    Ok(())
}

pub(super) fn default_username(email: &str) -> String {
    let local = email.split('@').next().unwrap_or_default();
    local.chars().take(profile::MAX_USERNAME).collect()
}

fn banned() -> Failure {
    Failure::new("user_banned", "the user is banned")
}

fn revoked(reason: Option<&str>) -> Failure {
    let failure = Failure::new("session_revoked", "the session was revoked");
    match reason {
        Some(reason) => failure.with_param("reason", reason),
        None => failure,
    }
}

/// Ends every session of the user and blocks them.
pub(super) fn ban(state: &mut State, user_id: &str) {
    if let Some(user) = state.user_mut(user_id) {
        user.banned = true;
    }
    state.revoke_sessions(user_id, "banned");
}

/// The most recent code sent to `email`, for any purpose.
pub(super) fn latest_code(state: &State, email: &str) -> Option<String> {
    let email = normalize_email(email);
    state
        .codes
        .iter()
        .filter(|((_, address), _)| *address == email)
        .max_by_key(|(_, entry)| entry.issued_at)
        .map(|(_, entry)| entry.code.clone())
}
