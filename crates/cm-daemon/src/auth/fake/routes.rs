//! Which handler answers which method and path.

use hyper::{Method, StatusCode, header};
use uuid::Uuid;

use super::failure::Failure;
use super::http::{Call, Reply};
use super::session::{self, Caller};
use super::state::State;
use super::{
    Shared, accounts, deliveries, developers, feedback, mailbox_proxies, monitoring, options,
    page_uploads, pages, passkeys, plugin_tokens, plugins, profile, releases, turnstile,
    web_sign_in,
};
use crate::auth::signed::{ManifestPayload, Signed, VERSION};
use crate::auth::wire::{
    AccountCreated, AccountRename, AccountRenamed, CodeRequest, NewAccount, UpdateMe,
};

pub(super) const PLATFORMS: [&str; 2] = ["macos-arm64", "windows-x64"];

pub(super) fn handle(shared: &Shared, call: &Call) -> Result<Reply, Failure> {
    let segments: Vec<&str> = call.path.trim_start_matches('/').split('/').collect();
    let mut guard = shared.lock();
    let state = &mut *guard;
    releases::enforce_minimum(state, call)?;
    match (&call.method, segments.as_slice()) {
        (&Method::GET, ["healthz"]) => Ok(Reply::Text("ok")),
        (&Method::GET, ["v1", "updates"]) => releases::updates(state, call, &shared.origin),
        (&Method::GET, ["downloads", platform, version, file]) => {
            releases::download(state, call, platform, version, file)
        }
        (&Method::GET, ["turnstile"]) => Ok(turnstile::page()),

        (&Method::GET, ["v1", "auth", "options"]) => {
            options::answer(state.sign_in_options, state.web.methods)
        }
        (&Method::GET, ["auth", "app"]) => web_sign_in::start(state, call),
        (&Method::POST, ["v1", "auth", "app", "token"]) => {
            Reply::json(&web_sign_in::token(state, call)?)
        }
        (&Method::GET, ["passkeys", "new"]) => passkeys::page(state, call),
        (&Method::POST, ["v1", "auth", "code"]) => {
            let request: CodeRequest = call.json()?;
            let check = session::Check {
                is_required: state.sign_in_options.is_turnstile_required(),
                is_token_accepted: !state.reject_turnstile,
            };
            session::send_code(state, &request, check)?;
            Ok(Reply::Empty)
        }
        (&Method::POST, ["v1", "auth", "register"]) => {
            Reply::json(&session::register(state, &call.json()?)?)
        }
        (&Method::POST, ["v1", "auth", "login"]) => {
            Reply::json(&session::login(state, &call.json()?)?)
        }
        (&Method::POST, ["v1", "auth", "refresh"]) => {
            Reply::json(&session::refresh(state, &call.json()?)?)
        }
        (&Method::POST, ["v1", "auth", "logout"]) => {
            let caller = caller(state, call)?;
            session::logout(state, &caller);
            Ok(Reply::Empty)
        }

        (&Method::GET, ["v1", "me"]) => {
            let caller = caller(state, call)?;
            Reply::json(&profile::me_answer(state, &caller.user_id))
        }
        (&Method::PATCH, ["v1", "me"]) => {
            let caller = caller(state, call)?;
            let update: UpdateMe = call.json()?;
            Reply::json(&profile::rename(state, &caller.user_id, &update.username)?)
        }
        (&Method::PUT, ["v1", "me", "avatar"]) => {
            let caller = caller(state, call)?;
            let content_type = call.header(header::CONTENT_TYPE.as_str());
            Reply::json(&profile::set_avatar(
                state,
                &caller.user_id,
                content_type,
                &call.body,
            )?)
        }
        (&Method::DELETE, ["v1", "me", "avatar"]) => {
            let caller = caller(state, call)?;
            Reply::json(&profile::remove_avatar(state, &caller.user_id))
        }
        (&Method::GET, ["v1", "me", "passkeys"]) => {
            let caller = caller(state, call)?;
            passkeys::list(state, &caller.user_id)
        }
        (&Method::POST, ["v1", "me", "passkeys", "ticket"]) => {
            let caller = caller(state, call)?;
            passkeys::ticket(state, &caller.user_id, &shared.origin)
        }
        (&Method::DELETE, ["v1", "me", "passkeys", id]) => {
            let caller = caller(state, call)?;
            passkeys::remove(state, &caller.user_id, id)
        }
        (&Method::GET, ["v1", "me", "identities"]) => {
            let caller = caller(state, call)?;
            passkeys::identities(state, &caller.user_id)
        }
        (&Method::GET, ["v1", "avatars", id]) => {
            let caller = caller(state, call)?;
            let avatar = profile::avatar(state, &caller.user_id, id)?;
            Ok(Reply::Image {
                mime: avatar.mime.clone(),
                bytes: avatar.bytes.clone(),
            })
        }

        (&Method::GET, ["v1", "announcements"]) => {
            let now = state.now();
            let seats = if caller(state, call).is_ok() {
                state.seat_announcements.as_slice()
            } else {
                &[]
            };
            let current: Vec<_> = state
                .announcements
                .iter()
                .chain(seats)
                .filter(|item| {
                    item.starts_at.is_none_or(|starts| starts <= now)
                        && item.ends_at.is_none_or(|ends| ends > now)
                })
                .cloned()
                .collect();
            Reply::json(&current)
        }

        (&Method::GET, ["v1", "accounts"]) => {
            let caller = caller(state, call)?;
            Reply::json(&accounts::list(state, &caller.user_id))
        }
        (&Method::POST, ["v1", "accounts"]) => {
            let caller = caller(state, call)?;
            check_device(call)?;
            let new: NewAccount = call.json()?;
            let account = accounts::register(state, &caller.user_id, &new.id, &new.name)?;
            Reply::json(&AccountCreated { account })
        }
        (&Method::PATCH, ["v1", "accounts", id]) => {
            let caller = caller(state, call)?;
            let rename: AccountRename = call.json()?;
            let account = accounts::rename(state, &caller.user_id, id, &rename.name)?;
            Reply::json(&AccountRenamed { account })
        }
        (&Method::DELETE, ["v1", "accounts", id]) => {
            let caller = caller(state, call)?;
            check_device(call)?;
            accounts::remove(state, &caller.user_id, id)?;
            Reply::json(&serde_json::json!({}))
        }
        (&Method::GET, ["v1", "components"]) => {
            caller(state, call)?;
            let platform = call
                .query("platform")
                .filter(|platform| PLATFORMS.contains(&platform.as_str()))
                .ok_or_else(|| Failure::invalid("platform must be macos-arm64 or windows-x64"))?;
            let components = state.components.get(&platform).cloned().ok_or_else(|| {
                Failure::new("not_found", "no manifest is active for the platform")
            })?;
            let payload = ManifestPayload {
                v: VERSION,
                typ: "manifest".to_owned(),
                version: "fake-1".to_owned(),
                components,
                platform,
                issued_at: state.now(),
            };
            Reply::json(&Signed::sign(&payload, &shared.key_id, &shared.key))
        }

        (&Method::GET, ["v1", "monitoring"]) => {
            let caller = caller(state, call)?;
            let list = monitoring::list(state, &caller)?;
            plugins::add_to_list(list, state, &shared.key_id, &shared.key)
        }
        (&Method::GET, ["v1", "monitoring", "plugins", id]) => {
            caller(state, call)?;
            plugins::download(state, id)
        }
        (&Method::POST, ["v1", "monitoring", "events"]) => {
            let caller = caller(state, call)?;
            monitoring::report(
                state,
                &caller,
                call.header("x-cm-device"),
                call.header("x-cm-app-version"),
                &call.body,
            )
        }
        (&Method::POST, ["v1", "monitoring", "proxy-applied"]) => {
            let caller = caller(state, call)?;
            mailbox_proxies::applied(state, &caller, call)
        }

        (&Method::GET, ["v1", "deliveries"]) => {
            let caller = caller(state, call)?;
            deliveries::list(state, &caller.user_id, call)
        }
        (&Method::GET, ["v1", "deliveries", id, "file"]) => {
            let caller = caller(state, call)?;
            deliveries::file(state, &caller.user_id, id, call)
        }
        (&Method::POST, ["v1", "deliveries", id, "claim"]) => {
            let caller = caller(state, call)?;
            deliveries::claim(state, &caller.user_id, id)
        }
        (&Method::POST, ["v1", "deliveries", id, "result"]) => {
            let caller = caller(state, call)?;
            deliveries::result(state, &caller.user_id, id, call)
        }
        (&Method::GET, ["v1", "managed-accounts"]) => {
            let caller = caller(state, call)?;
            deliveries::managed(state, &caller.user_id)
        }
        (&Method::POST, ["v1", "managed-accounts", id, "proxy-applied"]) => {
            let caller = caller(state, call)?;
            deliveries::applied(state, &caller.user_id, id, call)
        }

        (&Method::POST, ["v1", "feedback"]) => {
            let caller = caller(state, call)?;
            feedback::create(state, &caller.user_id, call)
        }
        (&Method::PUT, ["v1", "feedback", id, "content"]) => {
            let caller = caller(state, call)?;
            feedback::content(state, &caller.user_id, id, call)
        }
        (&Method::POST, ["v1", "feedback", id, "complete"]) => {
            let caller = caller(state, call)?;
            feedback::complete(state, &caller.user_id, id)
        }
        (&Method::DELETE, ["v1", "feedback", id]) => {
            let caller = caller(state, call)?;
            feedback::cancel(state, &caller.user_id, id)
        }

        (&Method::POST, ["v1", "pages", "uploads"]) => {
            let caller = caller(state, call)?;
            page_uploads::start_upload(state, &caller.user_id, call)
        }
        (&Method::PUT, ["v1", "pages", "uploads", id, "content"]) => {
            let caller = caller(state, call)?;
            page_uploads::chunk(state, &caller.user_id, id, call)
        }
        (&Method::DELETE, ["v1", "pages", "uploads", id]) => {
            let caller = caller(state, call)?;
            page_uploads::drop_upload(state, &caller.user_id, id)
        }
        (&Method::POST, ["v1", "pages"]) => {
            let caller = caller(state, call)?;
            pages::create(state, &caller.user_id, call)
        }
        (&Method::GET, ["v1", "pages"]) => {
            let caller = caller(state, call)?;
            pages::list(state, &caller.user_id)
        }
        (&Method::GET, ["v1", "pages", id]) => {
            let caller = caller(state, call)?;
            pages::get(state, &caller.user_id, id)
        }
        (&Method::PATCH, ["v1", "pages", id]) => {
            let caller = caller(state, call)?;
            pages::change(state, &caller.user_id, id, call)
        }
        (&Method::DELETE, ["v1", "pages", id]) => {
            let caller = caller(state, call)?;
            pages::delete(state, &caller.user_id, id)
        }
        (&Method::GET, ["v1", "developer", "me"]) => {
            let caller = caller(state, call)?;
            developers::me(state, &caller.user_id)
        }
        (&Method::GET, ["v1", "developer", "applications", "me"]) => {
            let caller = caller(state, call)?;
            developers::application(state, &caller.user_id)
        }
        (&Method::POST, ["v1", "developer", "applications"]) => {
            let caller = caller(state, call)?;
            developers::apply(state, &caller.user_id, call)
        }
        (&Method::GET, ["v1", "store", "status"]) => {
            caller(state, call)?;
            Reply::json(&serde_json::json!({ "open": state.store_open }))
        }
        (&Method::POST, ["v1", "store", "plugins", _, "token"]) => {
            caller(state, call)?;
            plugin_tokens::issue(state)
        }

        (_, segments) if is_route(segments) => {
            Err(Failure::invalid("method not allowed").with_status(StatusCode::METHOD_NOT_ALLOWED))
        }
        _ => Err(Failure::not_found()),
    }
}

fn caller(state: &State, call: &Call) -> Result<Caller, Failure> {
    session::authenticate(state, call.bearer())
}

/// `X-CM-Device`, which account changes must come with.
fn check_device(call: &Call) -> Result<(), Failure> {
    call.header("x-cm-device")
        .filter(|value| Uuid::parse_str(value).is_ok())
        .map(drop)
        .ok_or_else(|| Failure::invalid("the X-CM-Device header must be the device's UUID"))
}

fn is_route(segments: &[&str]) -> bool {
    matches!(
        segments,
        ["healthz" | "turnstile"]
            | ["auth", "app"]
            | ["passkeys", "new"]
            | ["v1", "auth", "app", "token"]
            | ["v1", "me", "passkeys" | "identities"]
            | ["v1", "me", "passkeys", _]
            | [
                "v1",
                "auth",
                "options" | "code" | "register" | "login" | "refresh" | "logout"
            ]
            | ["v1", "me" | "announcements"]
            | [
                "v1",
                "accounts"
                    | "components"
                    | "monitoring"
                    | "deliveries"
                    | "managed-accounts"
                    | "feedback"
                    | "pages"
            ]
            | ["v1", "deliveries", _, "file" | "claim" | "result"]
            | ["v1", "managed-accounts", _, "proxy-applied"]
            | ["v1", "feedback", _]
            | ["v1", "feedback", _, "content" | "complete"]
            | ["v1", "pages", _]
            | ["v1", "pages", "uploads", _]
            | ["v1", "pages", "uploads", _, "content"]
            | ["v1", "monitoring", "events" | "proxy-applied"]
            | ["v1", "monitoring", "plugins", _]
            | ["v1", "me", "avatar"]
            | ["v1", "avatars", _]
            | ["v1", "accounts", _]
            | ["v1", "developer", "me" | "applications"]
            | ["v1", "developer", "applications", "me"]
            | ["v1", "store", "status"]
            | ["v1", "store", "plugins", _, "token"]
    )
}
