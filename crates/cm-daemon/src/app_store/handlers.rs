//! `store.*` and `plugin.*`, as `dispatch` hands them over. The rest of `plugin.*` belongs to
//! installing and updating, and answers `unavailable` until that is done.

use std::sync::Arc;

use cm_model::Language;
use cm_proto::method::{self, Call, Method};
use cm_proto::{ApiError, ErrorCode};
use serde_json::Value;

use crate::daemon::Daemon;

pub(crate) async fn run(daemon: &Arc<Daemon>, call: Call) -> Result<Value, ApiError> {
    let store = &daemon.app_store;
    let language = |asked: Option<Language>| asked.unwrap_or_else(|| app_language(daemon));
    match call {
        Call::StoreStatusGet(()) => {
            if store.status_is_stale() {
                let store = Arc::clone(store);
                tokio::spawn(async move { store.refresh_status().await });
            }
            reply::<method::StoreStatusGet>(Ok(store.status()))
        }
        Call::StoreCatalogGet(query) => {
            let language = language(query.language);
            reply::<method::StoreCatalogGet>(store.catalog(query, language).await)
        }
        Call::StorePluginGet(query) => {
            let language = language(query.language);
            reply::<method::StorePluginGet>(store.plugin_page(query, language).await)
        }
        Call::StoreImageGet(query) => reply::<method::StoreImageGet>(store.image(query).await),
        Call::StoreReleaseNotesGet(query) => {
            let language = language(query.language);
            reply::<method::StoreReleaseNotesGet>(store.release_notes(query, language).await)
        }
        Call::StoreRatingGet(query) => reply::<method::StoreRatingGet>(store.rating(query).await),
        Call::StoreSetRating(params) => {
            reply::<method::StoreSetRating>(store.set_rating(params).await)
        }
        Call::StoreRemoveRating(query) => {
            reply::<method::StoreRemoveRating>(store.remove_rating(query).await)
        }
        Call::StoreRatingsGet(query) => {
            reply::<method::StoreRatingsGet>(store.ratings(query).await)
        }
        Call::StoreCommentsGet(query) => {
            reply::<method::StoreCommentsGet>(store.comments(query).await)
        }
        Call::StoreAddComment(params) => {
            reply::<method::StoreAddComment>(store.add_comment(params).await)
        }
        Call::StoreRemoveComment(params) => {
            reply::<method::StoreRemoveComment>(store.remove_comment(params).await)
        }
        Call::StoreLikeComment(params) => {
            reply::<method::StoreLikeComment>(store.like_comment(params).await)
        }
        Call::StoreReport(params) => reply::<method::StoreReport>(store.report(params).await),
        Call::PluginPreviewGet(params) => {
            let language = language(params.language);
            reply::<method::PluginPreviewGet>(store.preview(params, language).await)
        }
        other => Err(unavailable(other.name())),
    }
}

/// The language the app speaks.
fn app_language(daemon: &Daemon) -> Language {
    daemon
        .preferences
        .borrow()
        .language
        .resolve(cm_platform::system_locale().as_deref())
}

fn reply<M: Method>(result: Result<M::Output, ApiError>) -> Result<Value, ApiError> {
    serde_json::to_value(result?)
        .map_err(|error| ApiError::internal(format!("could not write the answer: {error}")))
}

/// What a method answers that this version of the app doesn't do yet.
pub(crate) fn unavailable(method: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        format!("{method} is not available in this version"),
    )
    .with_param("method", method)
}
