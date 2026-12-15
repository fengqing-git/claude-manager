//! `plugin.preview` (`docs/app-store.md`〈安裝面板與「這個插件會做的事」〉): the install panel.
//! What it says a plugin is and may do comes from the signed package document, checked first; only
//! the name, the icon, the publisher's name and the publisher's reasons come from the store's page,
//! which nobody signed.

use cm_model::Language;
use cm_proto::{ApiError, PluginPreview, PreviewPlugin};

use super::AppStore;
use super::abilities::abilities;
use super::package::invalid_package;
use super::server::not_understood;
use crate::update::version::Version;

impl AppStore {
    pub(super) async fn preview(
        &self,
        params: PreviewPlugin,
        language: Language,
    ) -> Result<PluginPreview, ApiError> {
        let (package, page) = tokio::join!(
            self.package(&params.slug, params.version.as_deref()),
            self.fetch_page(&params.slug),
        );
        let package = package?;
        let page = page?;
        let document = &package.document;
        if page.id() != document.plugin {
            return Err(invalid_package("plugin"));
        }
        if !document.native_allowed() {
            return Err(invalid_package("native"));
        }
        let (used, name) = page
            .name(language)
            .ok_or_else(|| not_understood("the plugin's page has no name"))?;
        self.refresh_blocklist_if_stale().await;
        Ok(PluginPreview {
            id: document.plugin.clone(),
            slug: document.slug.clone(),
            language: used,
            name,
            icon: page.icon(),
            publisher: page.publisher().unwrap_or_default(),
            tier: document.developer.tier,
            version: document.version.clone(),
            build: document.build,
            kind: document.kind,
            native: document.native,
            min_app: document.min_app.clone(),
            support: document.support(Version::current()),
            size: document.package.size,
            abilities: abilities(document, &page.whys(), language),
            blocked: self.blocked(&document.plugin, &document.version),
            package: package.id().to_owned(),
        })
    }
}
