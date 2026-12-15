//! `store.catalog` and `store.plugin` (`docs/app-store.md`).

use cm_model::Language;
use cm_proto::{
    ApiError, MAX_STORE_QUERY_CHARS, StoreCatalog, StoreCatalogQuery, StoreCatalogSort,
    StorePluginPage, StorePluginQuery,
};
use serde::Serialize;

use super::AppStore;
use super::server::{About, invalid, not_understood, with_query};
use super::text::{is_cursor, is_slug, is_uuid};
use super::wire::{self, WireCatalog, WirePage};
use crate::auth::client::Call;

/// A plugin's page: four languages of texts, each description up to 64 KiB.
const PAGE_LIMIT: usize = 2 * 1024 * 1024;

impl AppStore {
    pub(super) async fn catalog(
        &self,
        query: StoreCatalogQuery,
        language: Language,
    ) -> Result<StoreCatalog, ApiError> {
        let mut pairs: Vec<(&str, String)> = Vec::new();
        if let Some(words) = query
            .q
            .as_deref()
            .map(str::trim)
            .filter(|words| !words.is_empty())
        {
            if words.chars().count() > MAX_STORE_QUERY_CHARS || words.chars().any(char::is_control)
            {
                return Err(invalid("q"));
            }
            pairs.push(("q", words.to_owned()));
        }
        if let Some(category) = query.category {
            pairs.push(("category", name(category)));
        }
        if let Some(kind) = query.kind {
            pairs.push(("kind", name(kind)));
        }
        if let Some(publisher) = query.publisher.as_deref() {
            if !is_uuid(publisher) {
                return Err(invalid("publisher"));
            }
            pairs.push(("publisher", publisher.to_owned()));
        }
        // The store's own order is left unsaid: an older store knows no other.
        if let Some(sort) = query.sort.filter(|sort| *sort != StoreCatalogSort::Popular) {
            pairs.push(("sort", name(sort)));
        }
        if let Some(cursor) = query.cursor.as_deref() {
            if !is_cursor(cursor) {
                return Err(invalid("cursor"));
            }
            pairs.push(("cursor", cursor.to_owned()));
        }
        pairs.push(("lang", language.as_str().to_owned()));
        let path = with_query("/v1/store/catalog", &pairs);
        let about = About {
            what: "catalog",
            reference: "",
        };
        let bytes = self.ask(Call::get(path), about).await?;
        let wire: WireCatalog = serde_json::from_slice(&bytes).map_err(not_understood)?;
        let (items, featured, next, total) = wire::catalog(wire);
        Ok(StoreCatalog {
            language,
            items,
            next,
            total,
            featured,
        })
    }

    pub(super) async fn plugin_page(
        &self,
        query: StorePluginQuery,
        language: Language,
    ) -> Result<StorePluginPage, ApiError> {
        let wire = self.fetch_page(&query.slug).await?;
        wire::page(wire, language)
            .ok_or_else(|| not_understood(format_args!("the page of {} doesn't read", query.slug)))
    }

    /// A plugin's page as the store wrote it.
    pub(super) async fn fetch_page(&self, slug: &str) -> Result<WirePage, ApiError> {
        if !is_slug(slug) {
            return Err(invalid("slug"));
        }
        let call = Call::get(format!("/v1/store/plugins/{slug}")).limit(PAGE_LIMIT);
        let bytes = self.ask(call, About::plugin(slug)).await?;
        serde_json::from_slice(&bytes).map_err(not_understood)
    }
}

/// An enum's name on the wire, such as `developer-tools`.
fn name(value: impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(name)) => name,
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{PluginKind, StoreCategory};

    use super::*;

    #[test]
    fn enums_go_by_their_wire_names() {
        assert_eq!(name(StoreCategory::DeveloperTools), "developer-tools");
        assert_eq!(name(PluginKind::Account), "account");
        assert_eq!(name(StoreCatalogSort::Rating), "rating");
        assert_eq!(name(StoreCatalogSort::New), "new");
    }
}
