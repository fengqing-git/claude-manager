//! What only native plugins of Claude Manager's own developer get (`official.*`,
//! `cm_plugin_channel::official`): the calls and events there are, the permission each needs,
//! and what answers them. For every other plugin none of it exists.

use std::sync::Arc;

use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::windows::{
    CLOSE_FLOATING, CLOSE_LINKED, FLOATING_CLOSED, FLOATING_PERMISSION, LINKED_CLOSED,
    LINKED_PERMISSION, NEW_ENDPOINT, OPEN_LINKED,
};
use cm_plugin_channel::official::{
    BACKEND_TOKEN, BACKEND_TOKEN_PERMISSION, EndSession, SESSIONS_CHANGED, SESSIONS_END,
    SESSIONS_PERMISSION, SESSIONS_REQUEST,
};
use serde_json::Value;

use super::calls::Context;
use super::grants::{Asker, Grants, Plugin};
use super::news::News;
use super::services::{json, parse};
use super::windows::{self, Windows};

/// A public name and the permission it needs.
pub(super) type Row = (&'static str, &'static str);

pub(super) const CALLS: &[Row] = &[
    (SESSIONS_REQUEST, SESSIONS_PERMISSION),
    (SESSIONS_END, SESSIONS_PERMISSION),
    (BACKEND_TOKEN, BACKEND_TOKEN_PERMISSION),
    (NEW_ENDPOINT, LINKED_PERMISSION),
    (OPEN_LINKED, LINKED_PERMISSION),
    (CLOSE_LINKED, LINKED_PERMISSION),
    (CLOSE_FLOATING, FLOATING_PERMISSION),
];

/// Told through [`Official::news`].
pub(super) const EVENTS: &[Row] = &[
    (SESSIONS_CHANGED, SESSIONS_PERMISSION),
    (LINKED_CLOSED, LINKED_PERMISSION),
    (FLOATING_CLOSED, FLOATING_PERMISSION),
];

/// What stands behind them, one for all of the daemon's plugins.
pub(crate) struct Official {
    pub(super) news: Arc<News>,
    pub(super) grants: Arc<Grants>,
    pub(super) windows: Arc<Windows>,
}

impl Default for Official {
    fn default() -> Self {
        let news = Arc::new(News::default());
        Self {
            grants: Arc::new(Grants::new(Arc::clone(&news))),
            windows: Arc::new(Windows::new(Arc::clone(&news))),
            news,
        }
    }
}

/// Answers a call of [`CALLS`] that the gate let through.
pub(super) async fn answer(
    context: &Context,
    name: &str,
    params: Value,
) -> Result<Value, ApiError> {
    let grants = &context.official.grants;
    match name {
        SESSIONS_REQUEST => json(grants.request(asker(context), parse(params)?)?),
        SESSIONS_END => {
            let EndSession { grant } = parse(params)?;
            json(grants.end_for(&context.services.plugin, &grant).await?)
        }
        BACKEND_TOKEN => json(context.host.backend_token(&context.services.slug).await?),
        NEW_ENDPOINT | OPEN_LINKED | CLOSE_LINKED | CLOSE_FLOATING => {
            windows::calls::answer(context, name, params).await
        }
        _ => Err(ApiError::internal(format!("nothing answers {name}"))),
    }
}

fn asker(context: &Context) -> Asker {
    let services = &context.services;
    Asker {
        plugin: Plugin {
            id: services.plugin.clone(),
            slug: services.slug.clone(),
            name: services.name.clone(),
            names: services.names.clone(),
        },
        program: context.process.clone(),
        stop: context.stop.clone(),
        ended: context.caller.ended.clone(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use cm_plugin_channel::{OFFICIAL_PREFIX, RESERVED_PERMISSIONS};

    use super::*;

    #[test]
    fn every_name_is_there_once_and_needs_an_official_permission() {
        let mut names = BTreeSet::new();
        for (name, permission) in CALLS.iter().chain(EVENTS) {
            assert!(name.starts_with(OFFICIAL_PREFIX), "{name}");
            assert!(RESERVED_PERMISSIONS.contains(permission), "{name}");
            assert!(names.insert(*name), "{name} twice");
        }
    }
}
