//! The parts of a package's `cm-plugin.json` the app reads once the package checked out: its name,
//! icon and pages, the publisher's reasons for its permissions, the name of its program and the
//! files it gives accounts. What a plugin may do never comes from here but from the signed
//! document; the manifest is one of the files that document lists, so it is as trusted as the rest
//! of the package.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;
use std::path::Path;

use cm_model::Language;
use cm_proto::{ApiError, FloatingCorner, PluginKind, PluginPlace, PluginPlacement};
use serde::Deserialize;

use super::checks::{WASM_TARGET, invalid};
use super::names::is_package_path;
use crate::app_store::{PackageDocument, Whys, plugin_name};
use crate::plugins::windows::FloatingPage;

pub(crate) const MANIFEST: &str = "cm-plugin.json";
/// A WebAssembly plugin's component in its package.
pub(crate) const COMPONENT: &str = "plugin.wasm";
const MAX_PAGE_ID_BYTES: usize = 32;

/// Text in each language its author wrote it in (`zh-TW`, `en`, …).
type Texts = BTreeMap<String, String>;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub(crate) name: String,
    /// Its name in the languages its publisher wrote one for; `name` stands in for the rest.
    #[serde(default)]
    pub(crate) names: Texts,
    pub(crate) slug: String,
    pub(crate) version: String,
    pub(crate) kind: PluginKind,
    #[serde(default)]
    pub(crate) native: bool,
    pub(crate) icon: String,
    #[serde(default)]
    pub(crate) permissions: Vec<Permission>,
    #[serde(default)]
    pub(crate) network: Option<Network>,
    #[serde(default)]
    pub(crate) ui: Option<Ui>,
    #[serde(default)]
    pub(crate) account: Option<AccountFiles>,
    pub(crate) build: Build,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Permission {
    pub(crate) scope: String,
    #[serde(default)]
    pub(crate) why: Texts,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Network {
    pub(crate) domains: Vec<Domain>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Domain {
    pub(crate) host: String,
    #[serde(default)]
    pub(crate) why: Texts,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Ui {
    pub(crate) placements: Vec<Placement>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Placement {
    pub(crate) id: String,
    #[serde(rename = "where")]
    pub(crate) place: PluginPlace,
    pub(crate) entry: String,
    pub(crate) title: Texts,
    /// Shown in a small window above all others instead of an ordinary one.
    #[serde(default)]
    pub(crate) floating: Option<Floating>,
}

/// The size of the page alone, and where its window goes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Floating {
    pub(crate) width: u32,
    pub(crate) height: u32,
    #[serde(default)]
    pub(crate) corner: FloatingCorner,
}

impl Floating {
    /// What the store lets a manifest say.
    const WIDTHS: RangeInclusive<u32> = 240..=640;
    const HEIGHTS: RangeInclusive<u32> = 80..=480;

    fn fits(&self) -> bool {
        Self::WIDTHS.contains(&self.width) && Self::HEIGHTS.contains(&self.height)
    }
}

/// The files an account-level plugin gives its accounts' Claude, as the manifest names them;
/// the package has them under `account/`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(crate) struct AccountFiles {
    #[serde(default)]
    pub(crate) skills: Vec<String>,
    #[serde(default)]
    pub(crate) commands: Vec<String>,
    #[serde(default)]
    pub(crate) agents: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct Build {
    #[serde(default)]
    pub(crate) rust: Option<RustBuild>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct RustBuild {
    pub(crate) package: String,
}

impl Manifest {
    /// Reads the manifest of the package unpacked in `folder` and checks it agrees with the
    /// signed document, and that every file it names is one the document lists.
    pub(crate) fn read(folder: &Path, document: &PackageDocument) -> Result<Self, ApiError> {
        let bytes = std::fs::read(folder.join(MANIFEST))
            .map_err(|_| invalid("manifest", "the package has no manifest"))?;
        let manifest: Self = serde_json::from_slice(&bytes)
            .map_err(|_| invalid("manifest", "the manifest is not one this app reads"))?;
        manifest.agrees_with(document)?;
        Ok(manifest)
    }

    fn agrees_with(&self, document: &PackageDocument) -> Result<(), ApiError> {
        let listed = |path: &str| document.files.iter().any(|file| file.path == path);
        if self.slug != document.slug
            || self.version != document.version
            || self.kind != document.kind
            || self.native != document.native
        {
            return Err(invalid(
                "manifest",
                "the manifest and the signed document disagree",
            ));
        }
        let is_plain =
            |name: &String| !name.trim().is_empty() && !name.chars().any(char::is_control);
        if !is_plain(&self.name) || !self.names.values().all(is_plain) {
            return Err(invalid("manifest", "the plugin's name is not plain text"));
        }
        let mut named = vec![self.icon.clone()];
        let mut ids: Vec<&str> = Vec::new();
        for placement in self.placements() {
            if !is_page_id(&placement.id) || ids.contains(&placement.id.as_str()) {
                return Err(invalid(
                    "manifest",
                    "a page's id is malformed or used twice",
                ));
            }
            ids.push(&placement.id);
            if !placement.entry.starts_with("ui/") {
                return Err(invalid("manifest", "a page is not under ui/"));
            }
            named.push(placement.entry.clone());
            let is_odd = placement
                .floating
                .as_ref()
                .is_some_and(|floating| placement.place != PluginPlace::Window || !floating.fits());
            if is_odd {
                return Err(invalid("manifest", "a page can't float that way"));
            }
        }
        named.extend(self.account_files());
        if document.native {
            let package = self
                .program_name()
                .ok_or_else(|| invalid("manifest", "a native plugin's program has no name"))?;
            named.extend(
                document
                    .targets
                    .iter()
                    .map(|target| program_path(target, package)),
            );
        } else {
            named.push(COMPONENT.to_owned());
        }
        if named
            .iter()
            .all(|path| is_package_path(path) && listed(path))
        {
            Ok(())
        } else {
            Err(invalid(
                "missing_file",
                "the manifest names a file the package lacks",
            ))
        }
    }

    /// Its name for people reading `language`.
    pub(crate) fn name_in(&self, language: Language) -> String {
        plugin_name(&self.names, &self.name, language).to_owned()
    }

    pub(crate) fn placements(&self) -> &[Placement] {
        self.ui.as_ref().map_or(&[], |ui| ui.placements.as_slice())
    }

    pub(crate) fn page_ids(&self) -> Vec<String> {
        self.placements()
            .iter()
            .map(|page| page.id.clone())
            .collect()
    }

    pub(crate) fn floating_pages(&self) -> Vec<FloatingPage> {
        self.placements()
            .iter()
            .filter_map(|placement| {
                let floating = placement.floating.as_ref()?;
                Some(FloatingPage {
                    id: placement.id.clone(),
                    titles: placement.title.clone(),
                    width: floating.width,
                    height: floating.height,
                    corner: floating.corner,
                })
            })
            .collect()
    }

    /// Its pages, titled in `language`; none floats unless the plugin `may_float`.
    pub(crate) fn placements_in(
        &self,
        language: Language,
        may_float: bool,
    ) -> Vec<PluginPlacement> {
        self.placements()
            .iter()
            .map(|placement| PluginPlacement {
                id: placement.id.clone(),
                place: placement.place,
                entry: placement.entry.clone(),
                title: pick(&placement.title, language)
                    .unwrap_or(&placement.id)
                    .to_owned(),
                floating: may_float && placement.floating.is_some(),
            })
            .collect()
    }

    /// The publisher's reasons, for `app_store::abilities`.
    pub(crate) fn whys(&self) -> Whys {
        let mut whys = Whys::default();
        for permission in &self.permissions {
            if !permission.why.is_empty() {
                whys.scopes
                    .insert(permission.scope.clone(), permission.why.clone());
            }
        }
        for domain in self.network.iter().flat_map(|network| &network.domains) {
            if !domain.why.is_empty() {
                whys.hosts.insert(domain.host.clone(), domain.why.clone());
            }
        }
        whys
    }

    /// The files under `account/` it gives its accounts, in the package's paths.
    pub(crate) fn account_files(&self) -> Vec<String> {
        let Some(files) = &self.account else {
            return Vec::new();
        };
        files
            .skills
            .iter()
            .chain(&files.commands)
            .chain(&files.agents)
            .map(|path| format!("account/{path}"))
            .collect()
    }

    /// A native plugin's program, by `build.rust.package`.
    pub(crate) fn program_name(&self) -> Option<&str> {
        let package = &self.build.rust.as_ref()?.package;
        let bytes = package.as_bytes();
        let is_name = (1..=64).contains(&bytes.len())
            && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'));
        is_name.then_some(package.as_str())
    }
}

/// Where a native plugin keeps its program for `target`.
pub(crate) fn program_path(target: &str, package: &str) -> String {
    let suffix = if target.contains("windows") {
        ".exe"
    } else {
        ""
    };
    format!("bin/{target}/{package}{suffix}")
}

/// The program or component a plugin runs here, as a path in its package.
pub(crate) fn runnable(manifest: &Manifest, target: Option<&str>) -> Option<String> {
    if !manifest.native {
        return Some(COMPONENT.to_owned());
    }
    let target = target.filter(|target| *target != WASM_TARGET)?;
    Some(program_path(target, manifest.program_name()?))
}

/// `[a-z][a-z0-9-]{0,31}`.
fn is_page_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    (1..=MAX_PAGE_ID_BYTES).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
}

/// The text for `language`: the other Chinese for Chinese, then English, then any.
pub(crate) fn pick(texts: &Texts, language: Language) -> Option<&str> {
    let order: &[&str] = match language {
        Language::ZhTw => &["zh-TW", "zh-CN", "en"],
        Language::ZhCn => &["zh-CN", "zh-TW", "en"],
        Language::Ja => &["ja", "en"],
        Language::En => &["en"],
    };
    order
        .iter()
        .find_map(|code| texts.get(*code))
        .or_else(|| texts.values().next())
        .map(String::as_str)
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
