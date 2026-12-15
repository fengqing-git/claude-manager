use cm_proto::{ErrorCode, PluginKind, PublisherTier};
use serde_json::{Value, json};

use super::{Here, Installed, check, is_known_permission, limits};
use crate::app_store::PackageDocument;
use crate::plugins::install::release::Release;
use crate::plugins::install::testing::document_with;
use crate::update::version::Version;

const ID: &str = "5f0c8a52-7c1e-4b0e-9a56-2d4c1f7b9e10";

fn here() -> Here {
    Here {
        app: Version::parse("1.0.0").expect("a version"),
        target: Some("aarch64-apple-darwin"),
    }
}

fn installed(version: &str, build: u32) -> Installed<'static> {
    Installed {
        id: ID,
        kind: PluginKind::App,
        release: Release::new(version, build).expect("a release"),
    }
}

fn reason(document: &PackageDocument, installed_one: Option<Installed<'_>>) -> String {
    let error = check(document, "weather-helper", installed_one, here()).expect_err("refused");
    assert_eq!(error.code, ErrorCode::PluginPackageInvalid, "{error:?}");
    error.param("reason").unwrap_or_default().to_owned()
}

#[test]
fn accepts_a_sound_document_and_answers_its_release() {
    let document = document_with(|_| {});
    let release = check(&document, "weather-helper", None, here()).expect("accepted");
    assert_eq!(release, Release::new("1.2.0", 1).expect("a release"));
    let update = check(
        &document,
        "weather-helper",
        Some(installed("1.1.9", 7)),
        here(),
    );
    assert!(update.is_ok(), "{update:?}");
    let rebuilt = check(
        &document_with(|d| d["build"] = json!(2)),
        "weather-helper",
        Some(installed("1.2.0", 1)),
        here(),
    );
    assert!(rebuilt.is_ok(), "{rebuilt:?}");
}

#[test]
fn refuses_a_document_of_another_plugin() {
    assert_eq!(
        reason(&document_with(|d| d["slug"] = json!("other-plugin")), None),
        "slug"
    );
    let other_id = document_with(|d| d["plugin"] = json!("0e9d8c7b-6a5f-4e3d-9c2b-1a0f9e8d7c6b"));
    assert_eq!(reason(&other_id, Some(installed("1.0.0", 1))), "plugin");
    let account = document_with(|d| d["kind"] = json!("account"));
    assert_eq!(reason(&account, Some(installed("1.0.0", 1))), "kind");
    assert_eq!(
        reason(&document_with(|d| d["plugin"] = json!("NOT-A-UUID")), None),
        "document"
    );
}

#[test]
fn versions_only_go_up() {
    let document = document_with(|_| {});
    assert_eq!(reason(&document, Some(installed("1.2.0", 1))), "not_newer");
    assert_eq!(reason(&document, Some(installed("1.2.0", 2))), "not_newer");
    assert_eq!(reason(&document, Some(installed("1.10.0", 1))), "not_newer");
    assert_eq!(
        reason(&document_with(|d| d["version"] = json!("1.2")), None),
        "version"
    );
    assert_eq!(
        reason(&document_with(|d| d["build"] = json!(0)), None),
        "version"
    );
}

#[test]
fn needs_an_app_at_least_as_new_as_it_says() {
    let error = check(
        &document_with(|d| d["minApp"] = json!("1.0.1")),
        "weather-helper",
        None,
        here(),
    )
    .expect_err("refused");
    assert_eq!(error.code, ErrorCode::PluginNeedsNewerApp);
    assert_eq!(error.param("minimum"), Some("1.0.1"));
    assert!(
        check(
            &document_with(|d| d["minApp"] = json!("1.0.0")),
            "weather-helper",
            None,
            here()
        )
        .is_ok()
    );
}

#[test]
fn runs_programs_only_of_official_publishers_built_for_here() {
    let native = |tier: &str, targets: Value| {
        document_with(|d| {
            d["native"] = json!(true);
            d["developer"]["tier"] = json!(tier);
            d["targets"] = targets;
        })
    };
    let official = native(
        "official",
        json!(["aarch64-apple-darwin", "x86_64-pc-windows-msvc"]),
    );
    assert!(check(&official, "weather-helper", None, here()).is_ok());
    assert_eq!(
        reason(&native("partner", json!(["aarch64-apple-darwin"])), None),
        "native_not_allowed"
    );
    assert_eq!(
        reason(&native("regular", json!(["aarch64-apple-darwin"])), None),
        "native_not_allowed"
    );
    let elsewhere = native("official", json!(["x86_64-pc-windows-msvc"]));
    let error = check(&elsewhere, "weather-helper", None, here()).expect_err("refused");
    assert_eq!(error.code, ErrorCode::PluginUnsupported);
    let nowhere = Here {
        target: None,
        ..here()
    };
    assert!(check(&official, "weather-helper", None, nowhere).is_err());
    assert_eq!(
        reason(&native("official", json!(["wasm32-wasip3"])), None),
        "targets"
    );
    assert_eq!(
        reason(
            &document_with(|d| d["targets"] = json!(["aarch64-apple-darwin"])),
            None
        ),
        "targets"
    );
    assert_eq!(
        reason(
            &document_with(|d| d["targets"] = json!(["wasm32-wasip3", "wasm32-wasip3"])),
            None
        ),
        "targets"
    );
}

#[test]
fn grants_only_permissions_it_knows() {
    let with = |permissions: Value, native: bool, tier: &str| {
        document_with(|d| {
            d["permissions"] = permissions;
            d["native"] = json!(native);
            d["developer"]["tier"] = json!(tier);
            if native {
                d["targets"] = json!(["aarch64-apple-darwin"]);
            }
        })
    };
    assert_eq!(
        reason(
            &with(json!(["chat.read", "files.everything"]), false, "partner"),
            None
        ),
        "unknown_scope"
    );
    assert_eq!(
        reason(
            &with(json!(["chat.read", "chat.read"]), false, "partner"),
            None
        ),
        "permissions"
    );
    assert_eq!(
        reason(&with(json!(["sessions.host"]), false, "official"), None),
        "scope_not_allowed"
    );
    assert_eq!(
        reason(&with(json!(["backend.token"]), false, "partner"), None),
        "scope_not_allowed"
    );
    assert!(
        check(
            &with(json!(["sessions.host", "notify"]), true, "official"),
            "weather-helper",
            None,
            here()
        )
        .is_ok()
    );
    assert!(is_known_permission("network") && is_known_permission("storage"));
    assert!(is_known_permission("sharePages") && !is_known_permission("sessions.host"));
    assert_eq!(
        reason(&document_with(|d| d["network"] = json!(["10.0.0.1"])), None),
        "network"
    );
    assert_eq!(
        reason(
            &document_with(|d| d["network"] = json!(["*.example.com"])),
            None
        ),
        "network"
    );
    assert_eq!(
        reason(
            &document_with(|d| d["network"] = json!(["example.com:443"])),
            None
        ),
        "network"
    );
}

#[test]
fn packages_stay_within_their_publishers_limit() {
    let partner = limits(PublisherTier::Partner);
    assert_eq!(partner.zip, 200 * 1024 * 1024);
    assert_eq!(partner.unpacked, 800 * 1024 * 1024);
    let too_large = document_with(|d| d["package"]["size"] = json!(partner.zip + 1));
    assert_eq!(reason(&too_large, None), "too_large");
    let regular = document_with(|d| {
        d["developer"]["tier"] = json!("regular");
        d["package"]["size"] = json!(limits(PublisherTier::Regular).zip + 1);
    });
    assert_eq!(reason(&regular, None), "too_large");
    assert_eq!(
        reason(
            &document_with(|d| d["package"]["sha256"] = json!("ABC")),
            None
        ),
        "package"
    );
}
