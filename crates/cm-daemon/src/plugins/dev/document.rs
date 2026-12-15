//! What the app writes for a package `cm-plugin` made, in place of the store's signed document:
//! the same fields, from the package's manifest and files, with the developer as the store
//! knows them; and the install panel for it. Native plugins and what only official plugins may
//! have are refused here, before anything is installed.

use std::io::Read;
use std::path::Path;

use cm_model::Language;
use cm_proto::{
    DevProblem, PluginAbilities, PluginAbility, PluginBlock, PluginPreview, PublisherTier,
};
use jiff::Timestamp;

use super::builder::problem;
use super::identity::Developer;
use super::report::Artifact;
use crate::app_store::document::{Developer as Publisher, PackageEntry, PackageFile};
use crate::app_store::{self, PackageDocument};
use crate::plugins::install::{Manifest, folder_plugin_id};
use crate::update::version::Version;

/// The package's manifest.
const MANIFEST: &str = "cm-plugin.json";
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
/// What every component is built for.
const WASM_TARGET: &str = "wasm32-wasip3";
/// Scopes every plugin has without listing them.
const IMPLIED: [&str; 3] = ["storage", "network", "ui"];

/// A package and what it is.
#[derive(Debug, Clone)]
pub(crate) struct Made {
    pub(crate) document: PackageDocument,
    pub(crate) manifest: Manifest,
}

/// The manifest in the package's zip, read and refused when it asks for what a plugin loaded
/// from a folder can't have.
pub(crate) fn read_manifest(zip: &Path) -> Result<(Manifest, serde_json::Value), DevProblem> {
    let unreadable = |what: String| problem("install_failed", what);
    let file = std::fs::File::open(zip)
        .map_err(|error| unreadable(format!("the package can't be opened: {error}")))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|error| unreadable(format!("the package is not a zip: {error}")))?;
    let entry = archive
        .by_name(MANIFEST)
        .map_err(|_| problem("not_a_plugin", "the package has no cm-plugin.json"))?;
    let mut bytes = Vec::new();
    entry
        .take(MAX_MANIFEST_BYTES)
        .read_to_end(&mut bytes)
        .map_err(|error| unreadable(format!("cm-plugin.json can't be read: {error}")))?;
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|error| {
        unreadable(format!("cm-plugin.json is not one this app reads: {error}"))
    })?;
    let json: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| unreadable(format!("cm-plugin.json can't be read: {error}")))?;
    if manifest.native {
        return Err(problem(
            "native_unsupported",
            "plugins with programs of their own can't be loaded from a folder yet",
        ));
    }
    if let Some(scope) = manifest
        .permissions
        .iter()
        .map(|permission| permission.scope.as_str())
        .find(|scope| is_official_only(scope))
    {
        let mut refused = problem(
            "official_only",
            format!("{scope} is only for official plugins"),
        );
        refused.file = Some(MANIFEST.to_owned());
        return Err(refused);
    }
    Ok((manifest, json))
}

fn is_official_only(scope: &str) -> bool {
    cm_plugin_channel::RESERVED_PERMISSIONS.contains(&scope)
        || scope.starts_with(cm_plugin_channel::OFFICIAL_PREFIX)
}

/// The document for `package`, build `build` of its folder, from `developer`.
pub(crate) fn make(
    package: &Artifact,
    manifest: Manifest,
    json: &serde_json::Value,
    developer: &Developer,
    build: u32,
    now: Timestamp,
) -> Made {
    let mut permissions: Vec<String> = Vec::new();
    for permission in &manifest.permissions {
        let scope = permission.scope.clone();
        if !IMPLIED.contains(&scope.as_str()) && !permissions.contains(&scope) {
            permissions.push(scope);
        }
    }
    let network = manifest
        .network
        .iter()
        .flat_map(|network| &network.domains)
        .map(|domain| domain.host.clone())
        .collect();
    let mut files: Vec<PackageEntry> = package
        .files
        .iter()
        .map(|file| PackageEntry {
            path: file.path.clone(),
            size: file.size,
            sha256: file.sha256.clone(),
        })
        .collect();
    files.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));
    let min_app = json
        .get("minApp")
        .and_then(serde_json::Value::as_str)
        .filter(|version| Version::parse(version).is_some())
        .map_or_else(|| Version::current().to_string(), str::to_owned);
    let document = PackageDocument {
        v: 1,
        typ: "folderPackage".to_owned(),
        plugin: folder_plugin_id(&manifest.slug),
        slug: manifest.slug.clone(),
        version: manifest.version.clone(),
        build,
        kind: manifest.kind,
        native: false,
        targets: vec![WASM_TARGET.to_owned()],
        developer: Publisher {
            id: developer.id.clone(),
            tier: runs_as(developer.tier),
        },
        permissions,
        network,
        package: PackageFile {
            sha256: package.sha256.clone(),
            size: package.size,
        },
        files,
        review: None,
        min_app,
        issued_at: now,
    };
    Made { document, manifest }
}

/// A plugin loaded from a folder never runs as an official one, whoever made it.
fn runs_as(tier: PublisherTier) -> PublisherTier {
    match tier {
        PublisherTier::Official => PublisherTier::Partner,
        other => other,
    }
}

/// The install panel for `made`, as the store's is for its plugins.
pub(crate) fn preview(
    made: &Made,
    developer: &Developer,
    blocked: Option<PluginBlock>,
    language: Language,
) -> PluginPreview {
    let document = &made.document;
    PluginPreview {
        id: document.plugin.clone(),
        slug: document.slug.clone(),
        language,
        name: made.manifest.name_in(language),
        icon: None,
        publisher: developer.name.clone(),
        tier: developer.tier,
        version: document.version.clone(),
        build: document.build,
        kind: document.kind,
        native: false,
        min_app: document.min_app.clone(),
        support: document.support(Version::current()),
        size: document.package.size,
        abilities: app_store::abilities(document, &made.manifest.whys(), language),
        blocked,
        package: document.package.sha256.clone(),
    }
}

/// What `new` may do that `old` may not.
pub(crate) fn added(old: &PluginAbilities, new: &PluginAbilities) -> PluginAbilities {
    let keep = |new: &[PluginAbility], old: &[PluginAbility]| -> Vec<PluginAbility> {
        new.iter()
            .filter(|ability| {
                !old.iter()
                    .any(|had| had.scope == ability.scope && had.host == ability.host)
            })
            .cloned()
            .collect()
    };
    PluginAbilities {
        sees: keep(&new.sees, &[old.sees.clone(), old.does.clone()].concat()),
        does: keep(&new.does, &[old.sees.clone(), old.does.clone()].concat()),
        connects: keep(&new.connects, &old.connects),
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use serde_json::json;
    use zip::write::SimpleFileOptions;

    use super::*;
    use crate::plugins::dev::report::ArtifactFile;

    fn developer(tier: PublisherTier) -> Developer {
        Developer {
            id: "b7d1e3c4-90ab-4c2d-8e6f-1a2b3c4d5e6f".into(),
            name: "Sky Studio".into(),
            tier,
            suspended: false,
        }
    }

    fn zip_with(folder: &Path, manifest: &serde_json::Value) -> std::path::PathBuf {
        let path = folder.join("weather-0.1.0.zip");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        zip.start_file(MANIFEST, SimpleFileOptions::default())
            .unwrap();
        zip.write_all(manifest.to_string().as_bytes()).unwrap();
        zip.finish().unwrap();
        path
    }

    fn manifest() -> serde_json::Value {
        json!({
            "schema": 1, "name": "Weather", "slug": "weather", "version": "0.1.0",
            "kind": "app", "language": "rust", "api": "1", "icon": "assets/icon.png",
            "build": {"rust": {"package": "weather"}},
            "permissions": [{"scope": "chat.send"}, {"scope": "storage"}, {"scope": "chat.send"}],
            "network": {"domains": [{"host": "api.open-meteo.com"}]},
            "minApp": "0.1.0"
        })
    }

    #[test]
    fn writes_the_document_a_store_package_would_have() {
        let folder = tempfile::tempdir().unwrap();
        let zip = zip_with(folder.path(), &manifest());
        let (manifest, json) = read_manifest(&zip).unwrap();
        let artifact = Artifact {
            kind: "package".into(),
            file: zip,
            size: 100,
            sha256: "ab".repeat(32),
            files: vec![
                ArtifactFile {
                    path: "plugin.wasm".into(),
                    size: 1,
                    sha256: "cd".repeat(32),
                },
                ArtifactFile {
                    path: "cm-plugin.json".into(),
                    size: 1,
                    sha256: "ef".repeat(32),
                },
            ],
        };
        let now = Timestamp::from_second(1_797_062_400).unwrap();
        let made = make(
            &artifact,
            manifest,
            &json,
            &developer(PublisherTier::Official),
            3,
            now,
        );
        let document = &made.document;
        assert_eq!(document.plugin, folder_plugin_id("weather"));
        assert_eq!((document.slug.as_str(), document.build), ("weather", 3));
        assert_eq!(document.permissions, ["chat.send"]);
        assert_eq!(document.network, ["api.open-meteo.com"]);
        assert_eq!(document.files[0].path, "cm-plugin.json", "by path");
        assert_eq!(
            document.developer.tier,
            PublisherTier::Partner,
            "never official"
        );
        assert_eq!(document.min_app, "0.1.0");
        let preview = preview(
            &made,
            &developer(PublisherTier::Regular),
            None,
            Language::En,
        );
        assert_eq!(preview.icon, None);
        assert_eq!(preview.publisher, "Sky Studio");
        assert_eq!(preview.package, "ab".repeat(32));
    }

    #[test]
    fn refuses_native_plugins_and_what_only_official_ones_may_have() {
        let folder = tempfile::tempdir().unwrap();
        let mut native = manifest();
        native["native"] = json!(true);
        let refused = read_manifest(&zip_with(folder.path(), &native)).unwrap_err();
        assert_eq!(refused.code, "native_unsupported");
        let mut reserved = manifest();
        reserved["permissions"] = json!([{"scope": "windows.linked"}]);
        let refused = read_manifest(&zip_with(folder.path(), &reserved)).unwrap_err();
        assert_eq!(refused.code, "official_only");
        assert!(refused.message.contains("windows.linked"));
    }

    #[test]
    fn says_what_a_new_build_may_do_beyond_the_one_before() {
        let ability = |scope: &str, host: Option<&str>| PluginAbility {
            scope: scope.into(),
            host: host.map(str::to_owned),
            text: scope.into(),
            why: None,
        };
        let old = PluginAbilities {
            sees: vec![ability("accounts.read", None)],
            does: vec![],
            connects: vec![ability("network", Some("a.example.com"))],
        };
        let new = PluginAbilities {
            sees: vec![ability("accounts.read", None)],
            does: vec![ability("chat.send", None)],
            connects: vec![
                ability("network", Some("a.example.com")),
                ability("network", Some("b.example.com")),
            ],
        };
        let more = added(&old, &new);
        assert!(more.sees.is_empty());
        assert_eq!(more.does[0].scope, "chat.send");
        assert_eq!(more.connects[0].host.as_deref(), Some("b.example.com"));
        assert!(added(&new, &new).is_empty());
    }
}
