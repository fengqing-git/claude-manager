//! The `developer.*` methods and `plugin.devTool`, as `dispatch` hands them over. None of them
//! reaches a phone or a plugin (`never` in the method table); a new key is in one answer only
//! and never logged, and a picture is read only from the path the person chose.

use std::sync::Arc;

use cm_proto::method::{self, Call, Method};
use cm_proto::{ApiError, DevAccess, ErrorCode};
use serde_json::Value;

use super::account;
use super::api::MemberApi;
use super::profile;
use crate::app_store::handlers::unavailable;
use crate::daemon::Daemon;
use crate::plugins::dev::tools::{self, DaemonBench, Failure, Origin};

pub(crate) async fn run(daemon: &Arc<Daemon>, call: Call) -> Result<Value, ApiError> {
    let api = MemberApi::new(Arc::clone(&daemon.auth));
    match call {
        Call::DeveloperApplicationGet(()) => {
            let state = account::application(&api).await;
            if let Ok(state) = &state {
                follow(daemon, account::access_of(state));
            }
            reply::<method::DeveloperApplicationGet>(state)
        }
        Call::DeveloperApply(params) => {
            let state = account::apply(&api, params).await;
            match &state {
                Ok(state) => follow(daemon, account::access_of(state)),
                Err(error) if error.code == ErrorCode::AlreadyDeveloper => {
                    follow(daemon, DevAccess::Developer);
                }
                Err(_) => {}
            }
            reply::<method::DeveloperApply>(state)
        }
        Call::DeveloperKeysGet(()) => reply::<method::DeveloperKeysGet>(account::keys(&api).await),
        Call::DeveloperCreateKey(params) => {
            reply::<method::DeveloperCreateKey>(account::create_key(&api, params).await)
        }
        Call::DeveloperRevokeKey(params) => {
            reply::<method::DeveloperRevokeKey>(account::revoke_key(&api, &params.id).await)
        }
        Call::DeveloperProfileGet(()) => {
            let state = profile::profile(&api).await;
            match &state {
                Ok(state) if state.developer.suspended => follow(daemon, DevAccess::Suspended),
                Ok(_) => follow(daemon, DevAccess::Developer),
                Err(error) => follow_refusal(daemon, error),
            }
            reply::<method::DeveloperProfileGet>(state)
        }
        Call::DeveloperUpdateProfile(params) => {
            let profile = profile::update(&api, params).await;
            if let Err(error) = &profile {
                follow_refusal(daemon, error);
            }
            reply::<method::DeveloperUpdateProfile>(profile)
        }
        Call::DeveloperSetAvatar(params) => {
            let profile = profile::set_avatar(&api, &params.file).await;
            if let Err(error) = &profile {
                follow_refusal(daemon, error);
            }
            reply::<method::DeveloperSetAvatar>(profile)
        }
        Call::DeveloperRemoveAvatar(()) => {
            let profile = profile::remove_avatar(&api).await;
            if let Err(error) = &profile {
                follow_refusal(daemon, error);
            }
            reply::<method::DeveloperRemoveAvatar>(profile)
        }
        Call::PluginDevTool(params) => {
            let answer = match DaemonBench::of(daemon) {
                Some(bench) => {
                    tools::call(&bench, &Origin::Computer, &params.name, params.arguments).await
                }
                None => Failure::new(
                    "unavailable",
                    "Developer mode is still starting in Claude Manager. Try again in a moment.",
                )
                .answer(),
            };
            reply::<method::PluginDevTool>(Ok(answer))
        }
        other => Err(unavailable(other.name())),
    }
}

/// Has developer mode ask the store again when it knows otherwise, so that the settings page
/// and `cm-plugins` follow an approval at once.
fn follow(daemon: &Daemon, expected: DevAccess) {
    let Some(dev) = daemon.developer_mode.get().cloned() else {
        return;
    };
    if dev.status().access != expected {
        tokio::spawn(async move { dev.recheck().await });
    }
}

/// Follows what the store's refusal tells of the person: no longer a developer, or suspended.
fn follow_refusal(daemon: &Daemon, error: &ApiError) {
    match error.code {
        ErrorCode::NotDeveloper => follow(daemon, DevAccess::NotDeveloper),
        ErrorCode::DeveloperSuspended => follow(daemon, DevAccess::Suspended),
        _ => {}
    }
}

fn reply<M: Method>(result: Result<M::Output, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(result?)
        .map_err(|error| ApiError::internal(format!("could not write the answer: {error}")))
}
