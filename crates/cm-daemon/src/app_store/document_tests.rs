//! The test vectors shared with the store's server (`fixtures/signed-documents.json`): every valid
//! document opens with its keys, every invalid one is refused for its reason.

use serde_json::Value;

use super::*;
use crate::auth::SignatureError;
use crate::auth::SigningKeys;
use crate::auth::signed::{Signed, SignedError};

const VECTORS: &str = include_str!("fixtures/signed-documents.json");
/// Far above any document of the vectors.
const LIMIT: usize = 1 << 20;

fn vectors() -> Value {
    serde_json::from_str(VECTORS).unwrap()
}

fn envelope(value: &Value) -> Signed {
    serde_json::from_value(value.clone()).unwrap()
}

fn keys(value: &Value) -> SigningKeys {
    SigningKeys::parse(value.as_str().unwrap()).unwrap()
}

/// The package document of the vectors.
pub(crate) fn package() -> PackageDocument {
    let json = vectors()["valid"]["storePackage"]["json"].clone();
    serde_json::from_str(json.as_str().unwrap()).unwrap()
}

#[test]
fn valid_documents_open_with_their_own_keys_only() {
    let vectors = vectors();
    let store = keys(&vectors["storeKeys"]);
    let server = keys(&vectors["serverKeys"]);
    let valid = &vectors["valid"];

    let signed = envelope(&valid["storePackage"]["envelope"]);
    let document: PackageDocument = signed.open_store_package(&store).unwrap();
    assert_eq!(document, package());
    assert_eq!(document.check(), Ok(()));
    assert_eq!(document.plugin, "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10");
    assert_eq!(
        (document.slug.as_str(), document.version.as_str()),
        ("weather-helper", "1.2.0")
    );
    assert_eq!(document.build, 1);
    assert_eq!(document.developer.tier, PublisherTier::Partner);
    assert_eq!(document.permissions, ["accounts.read", "chat.send"]);
    assert_eq!(document.network, ["api.open-meteo.com"]);
    assert_eq!(document.package.size, 48213);
    assert_eq!(document.files.len(), 3);
    assert_eq!(document.review.as_ref().unwrap().risk, Some(1));
    assert!(document.native_allowed());
    // Without the prefix, or with the server's keys, the same envelope is refused.
    assert_eq!(
        signed.open_strict::<PackageDocument>(&store, b"", LIMIT),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );
    assert_eq!(
        signed.open_store_package::<PackageDocument>(&server),
        Err(SignedError::Signature(SignatureError::UnknownKey))
    );

    let blocklist: BlocklistDocument = envelope(&valid["storeBlocklist"]["envelope"])
        .open_strict(&server, b"", LIMIT)
        .unwrap();
    assert_eq!(blocklist.serial, 1_797_062_400);
    assert_eq!(blocklist.items.len(), 2);
    assert!(
        envelope(&valid["storeBlocklist"]["envelope"])
            .open_store_package::<BlocklistDocument>(&server)
            .is_err()
    );

    let license: License = envelope(&valid["storeLicense"]["envelope"])
        .open_strict(&server, b"", LIMIT)
        .unwrap();
    assert_eq!(license.plugin, document.plugin);
    assert_eq!(license.features, ["base"]);
    assert!(
        envelope(&valid["storeLicense"]["envelope"])
            .open_strict::<License>(&store, b"", LIMIT)
            .is_err()
    );
}

#[test]
fn invalid_documents_are_refused_for_their_reason() {
    let vectors = vectors();
    let store = keys(&vectors["storeKeys"]);
    let server = keys(&vectors["serverKeys"]);
    let packages = &vectors["invalid"]["storePackage"];
    let package =
        |name: &str| envelope(&packages[name]).open_store_package::<PackageDocument>(&store);
    assert_eq!(
        package("withoutPrefix"),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );
    assert_eq!(
        package("anotherType"),
        Err(SignedError::Kind("storeLicense".into()))
    );
    for name in ["unknownKey", "serverKey"] {
        assert_eq!(
            package(name),
            Err(SignedError::Signature(SignatureError::UnknownKey)),
            "{name}"
        );
    }
    let licenses = &vectors["invalid"]["storeLicense"];
    let license =
        |name: &str| envelope(&licenses[name]).open_strict::<License>(&server, b"", LIMIT);
    assert_eq!(
        license("withPrefix"),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );
    assert_eq!(
        license("storeKey"),
        Err(SignedError::Signature(SignatureError::UnknownKey))
    );
    let names = |kind: &Value| kind.as_object().unwrap().len();
    assert_eq!(
        (names(packages), names(licenses)),
        (4, 2),
        "every vector is tried"
    );
}

#[test]
fn one_changed_byte_is_refused() {
    let vectors = vectors();
    let store = keys(&vectors["storeKeys"]);
    let signed = envelope(&vectors["valid"]["storePackage"]["envelope"]);
    let json = vectors["valid"]["storePackage"]["json"].as_str().unwrap();
    let changed = json.replace("\"size\":48213", "\"size\":48214");
    let tampered = Signed {
        payload: base64::Engine::encode(
            &base64::engine::general_purpose::URL_SAFE_NO_PAD,
            changed.as_bytes(),
        ),
        ..signed
    };
    assert_eq!(
        tampered.open_store_package::<PackageDocument>(&store),
        Err(SignedError::Signature(SignatureError::Mismatch))
    );
}

#[test]
fn missing_fields_and_wrong_types_refuse_the_document() {
    let json: Value =
        serde_json::from_str(vectors()["valid"]["storePackage"]["json"].as_str().unwrap()).unwrap();
    for field in ["review", "network", "minApp", "native"] {
        let mut without = json.clone();
        without.as_object_mut().unwrap().remove(field);
        assert!(
            serde_json::from_value::<PackageDocument>(without).is_err(),
            "{field}"
        );
    }
    let mut unreviewed = json.clone();
    unreviewed["review"] = Value::Null;
    unreviewed["extra"] = Value::Bool(true);
    assert_eq!(
        serde_json::from_value::<PackageDocument>(unreviewed)
            .unwrap()
            .review,
        None
    );
    let mut wrong = json;
    wrong["build"] = Value::String("1".into());
    assert!(serde_json::from_value::<PackageDocument>(wrong).is_err());
}

#[test]
fn packages_out_of_bounds_are_refused() {
    let checked = |change: &dyn Fn(&mut PackageDocument)| {
        let mut document = package();
        change(&mut document);
        document.check()
    };
    assert_eq!(
        checked(&|document| document.plugin = "WEATHER".into()),
        Err("id")
    );
    assert_eq!(
        checked(&|document| document.slug = "../x".into()),
        Err("slug")
    );
    assert_eq!(
        checked(&|document| document.version = "1.2".into()),
        Err("version")
    );
    assert_eq!(checked(&|document| document.build = 0), Err("build"));
    assert_eq!(
        checked(&|document| document.package.size = 201 * MIB),
        Err("package")
    );
    assert_eq!(
        checked(&|document| document.package.sha256 = "AB".repeat(32)),
        Err("package")
    );
    assert_eq!(
        checked(&|document| document.network = vec!["127.0.0.1".into()]),
        Err("network")
    );
    assert_eq!(
        checked(&|document| document.targets.clear()),
        Err("targets")
    );
    assert_eq!(
        checked(&|document| document.files[0].path = "../escape".into()),
        Err("files")
    );
    assert_eq!(
        checked(&|document| document.files[1].path = "Assets/Icon.png".into()),
        Err("files"),
        "the same path in another case"
    );
    assert_eq!(
        checked(&|document| document.files[1].path = "assets/icon.png/x".into()),
        Err("files"),
        "a file that is also a folder"
    );
    assert_eq!(
        checked(&|document| document.files[0].size = u64::MAX),
        Err("files")
    );
    let mut official = package();
    official.developer.tier = PublisherTier::Official;
    official.package.size = 500 * MIB;
    assert_eq!(official.check(), Ok(()));
}

#[test]
fn support_follows_the_minimum_the_targets_and_the_scopes() {
    let app = Version::parse("0.1.70").unwrap();
    let mut document = package();
    assert_eq!(document.support(app), PluginSupport::Supported);
    assert_eq!(
        document.support(Version::parse("0.1.69").unwrap()),
        PluginSupport::NeedsNewerApp
    );
    document.permissions.push("clipboard".into());
    assert_eq!(document.support(app), PluginSupport::NeedsNewerApp);
    let mut native = package();
    native.native = true;
    native.targets = vec!["sparc-sun-solaris".into()];
    assert_eq!(native.support(app), PluginSupport::Unsupported);
    assert!(!native.native_allowed());
    native.developer.tier = PublisherTier::Official;
    assert!(native.native_allowed());
    if let Some(here) = THIS_TARGET {
        native.targets.push(here.into());
        assert_eq!(native.support(app), PluginSupport::Supported);
    }
    let mut wasm_less = package();
    wasm_less.targets = vec!["aarch64-apple-darwin".into()];
    assert_eq!(wasm_less.support(app), PluginSupport::Unsupported);
}

#[test]
fn blocklists_stop_what_they_name() {
    let vectors = vectors();
    let mut list: BlocklistDocument =
        serde_json::from_str(vectors["valid"]["storeBlocklist"]["json"].as_str().unwrap()).unwrap();
    let weather = "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10";
    let notes = "c3a1f5d7-2b4e-4f60-8172-93a4b5c6d7e8";
    let blocked = list.blocked(weather, "9.9.9").unwrap();
    assert_eq!(blocked.action, PluginBlockAction::Disable);
    assert_eq!(blocked.reason, "把對話內容傳到外部網站");
    assert_eq!(
        list.blocked(notes, "1.0.1").unwrap().action,
        PluginBlockAction::Uninstall
    );
    assert_eq!(list.blocked(notes, "1.0.2"), None);
    assert_eq!(
        list.blocked("00000000-0000-0000-0000-000000000000", "1.0.0"),
        None
    );

    // With several entries for a plugin, uninstalling wins; an action this build doesn't know
    // stops it all the same.
    let mut second = list.items[0].clone();
    second.action = "uninstall".into();
    second.reason = "\u{202e}Gone\n".into();
    list.items.push(second);
    let blocked = list.blocked(weather, "1.2.0").unwrap();
    assert_eq!(blocked.action, PluginBlockAction::Uninstall);
    assert_eq!(blocked.reason, "Gone");
    list.items[2].action = "quarantine".into();
    assert_eq!(
        list.blocked(weather, "1.2.0").unwrap().action,
        PluginBlockAction::Disable
    );
    list.items[0].versions = BlockedVersions::Every("all".into());
    assert!(list.blocked(weather, "0.0.1").is_some());
}
