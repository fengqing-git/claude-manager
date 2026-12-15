//! `sharePages.*`: plugins see the pages that are still shared, may turn a link off but never
//! back on, and may bring its end closer but never push it away.

use cm_plugin_channel::ApiError;
use cm_proto::method::{SharePageList, SharePageSetEnabled, SharePageSetExpiry};
use cm_proto::{SharePage, SharePageStatus, SharePages};
use serde_json::Value;

use super::{Call, cut, refused};

fn is_shared(page: &SharePage) -> bool {
    page.enabled && page.status == SharePageStatus::Active
}

pub(super) async fn list(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    cut(call.daemon(params).await?, |pages: &mut SharePages| {
        pages.pages.retain(is_shared);
    })
}

pub(super) async fn set_enabled(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    if super::params::<SharePageSetEnabled>(&params)?.enabled {
        return Err(refused(
            "turns_off_only",
            Some("enabled"),
            "plugins turn links off only",
        ));
    }
    call.daemon(params).await
}

pub(super) async fn set_expiry(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let wanted = super::params::<SharePageSetExpiry>(&params)?;
    let later = || {
        refused(
            "sooner_only",
            Some("expiresAt"),
            "plugins only bring a link's end closer",
        )
    };
    let Some(expires_at) = wanted.expires_at else {
        return Err(later());
    };
    let pages = call.ask::<SharePageList>(&()).await?;
    let page = pages
        .pages
        .iter()
        .find(|page| page.id == wanted.id)
        .ok_or_else(|| ApiError::not_found("there is no such page"))?;
    if page.expires_at.is_some_and(|current| expires_at > current) {
        return Err(later());
    }
    call.daemon(params).await
}
