//! Makes the plugin API from the daemon's method table (`cm_proto::plugin_api`): `api.json`,
//! which everything else is made from, the WIT package plugins are built against, and a table of
//! every method for people. `api/README.md` says what the files hold.

mod api;
mod json;
mod model;
mod names;
mod overrides;
mod place;
mod prose;
mod repository;
mod rust;
mod table;
mod token;
mod ts;
mod types;
mod union;
mod unknown;
mod wit;

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;
use std::path::Path;

use cm_proto::plugin_api;
use thiserror::Error;

use crate::repository::Repository;

#[derive(Debug, Error)]
pub enum Error {
    #[error(transparent)]
    Read(#[from] repository::ReadError),
    #[error(transparent)]
    Api(#[from] api::ApiError),
    #[error("writing api.json")]
    Json(#[from] serde_json::Error),
}

/// The text of every generated file, by its path from the repository's root, `root`.
pub fn files(root: &Path) -> Result<BTreeMap<String, String>, Error> {
    let repository = Repository::read(root)?;
    let (methods, events) = (plugin_api::exposed(), plugin_api::exposed_events());
    let api = api::build(&repository, methods, events)?;

    let mut files = BTreeMap::from([
        ("api/api.json".to_owned(), json::text(&api)?),
        (
            "api/api-table.md".to_owned(),
            table::table(&api, methods, events),
        ),
    ]);
    let copied = repository
        .wit
        .into_iter()
        .map(|(name, text)| (name, wit::copy(&text)));
    for (name, text) in wit::files(&api).into_iter().chain(copied) {
        files.insert(format!("wit/plugin/{name}"), text);
    }
    Ok(files)
}
