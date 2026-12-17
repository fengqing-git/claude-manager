use cm_model::Language;
use cm_proto::{ErrorCode, PluginPlace};
use serde_json::{Value, json};

use super::{Manifest, pick, program_path, runnable};
use crate::app_store::PackageDocument;
use crate::plugins::install::testing::document_with;

const HASH: &str = "bc4a71180870f7945155fbb02f4b0a2e3faa2a62d6d31b7039013055ed19869a";

fn manifest_value() -> Value {
    json!({
        "schema": 1,
        "name": "Weather Helper",
        "slug": "weather-helper",
        "version": "1.2.0",
        "kind": "app",
        "language": "rust",
        "api": "1",
        "summary": {"zh-TW": "天氣", "zh-CN": "天气", "en": "Weather", "ja": "天気"},
        "icon": "assets/icon.png",
        "categories": ["productivity"],
        "build": {"rust": {"package": "weather_helper"}},
        "permissions": [
            {"scope": "chat.send", "why": {"en": "To post the forecast", "zh-TW": "貼出預報"}},
            {"scope": "accounts.read"}
        ],
        "network": {"domains": [{"host": "api.open-meteo.com", "why": {"en": "Forecasts"}}]},
        "ui": {"placements": [
            {"id": "main", "where": "sidebar", "entry": "ui/index.html", "title": {"en": "Weather", "ja": "天気"}}
        ]},
        "minApp": "0.1.0"
    })
}

fn document_listing(paths: &[&str], edit: impl FnOnce(&mut Value)) -> PackageDocument {
    document_with(|document| {
        document["files"] = paths
            .iter()
            .map(|path| json!({"path": path, "size": 1, "sha256": HASH}))
            .collect();
        edit(document);
    })
}

fn read(manifest: &Value, document: &PackageDocument) -> Result<Manifest, cm_proto::ApiError> {
    let folder = tempfile::tempdir().expect("a folder");
    std::fs::write(folder.path().join("cm-plugin.json"), manifest.to_string()).expect("written");
    Manifest::read(folder.path(), document)
}

const FILES: &[&str] = &[
    "assets/icon.png",
    "cm-plugin.json",
    "plugin.wasm",
    "ui/index.html",
];

#[test]
fn reads_what_the_app_shows() {
    let manifest = read(&manifest_value(), &document_listing(FILES, |_| {})).expect("read");
    assert_eq!(manifest.name, "Weather Helper");
    assert_eq!(manifest.page_ids(), ["main"]);
    let pages = manifest.placements_in(Language::Ja, true);
    assert_eq!(pages[0].place, PluginPlace::Sidebar);
    assert_eq!(pages[0].title, "天気");
    assert_eq!(
        manifest.placements_in(Language::ZhCn, true)[0].title,
        "Weather"
    );
    assert!(!pages[0].floating && manifest.floating_pages().is_empty());
    let whys = manifest.whys();
    assert_eq!(whys.scopes["chat.send"]["zh-TW"], "貼出預報");
    assert!(!whys.scopes.contains_key("accounts.read"));
    assert_eq!(whys.hosts["api.open-meteo.com"]["en"], "Forecasts");
    assert_eq!(
        runnable(&manifest, Some("aarch64-apple-darwin")).as_deref(),
        Some("plugin.wasm")
    );
}

#[test]
fn names_the_plugin_in_each_language_and_by_its_name_without_one() {
    let document = document_listing(FILES, |_| {});
    let mut value = manifest_value();
    value["names"] = json!({
        "zh-TW": "天氣小幫手",
        "zh-CN": "天气小帮手",
        "en": "Weather Helper",
        "ja": "お天気ヘルパー"
    });
    let manifest = read(&value, &document).expect("read");
    for (language, name) in [
        (Language::ZhTw, "天氣小幫手"),
        (Language::ZhCn, "天气小帮手"),
        (Language::En, "Weather Helper"),
        (Language::Ja, "お天気ヘルパー"),
    ] {
        assert_eq!(manifest.name_in(language), name);
    }
    value["name"] = json!("Weather");
    value["names"] = json!({"zh-TW": "天氣小幫手"});
    let manifest = read(&value, &document).expect("read");
    assert_eq!(manifest.name_in(Language::ZhCn), "天氣小幫手");
    assert_eq!(manifest.name_in(Language::Ja), "Weather");
    let manifest = read(&manifest_value(), &document).expect("read");
    assert!(manifest.names.is_empty());
    for language in Language::ALL {
        assert_eq!(manifest.name_in(*language), "Weather Helper");
    }
}

#[test]
fn refuses_a_manifest_that_disagrees_with_the_signed_document() {
    let document = document_listing(FILES, |_| {});
    for (key, value) in [
        ("slug", json!("other-plugin")),
        ("version", json!("1.2.1")),
        ("kind", json!("account")),
        ("native", json!(true)),
        ("name", json!(" ")),
        ("names", json!({"zh-CN": " "})),
        ("names", json!({"en": "Weather\u{7}"})),
    ] {
        let mut manifest = manifest_value();
        manifest[key] = value;
        let error = read(&manifest, &document).expect_err(key);
        assert_eq!(error.code, ErrorCode::PluginPackageInvalid, "{key}");
    }
    let folder = tempfile::tempdir().expect("a folder");
    assert!(Manifest::read(folder.path(), &document).is_err());
    std::fs::write(folder.path().join("cm-plugin.json"), "{not json").expect("written");
    assert!(Manifest::read(folder.path(), &document).is_err());
}

#[test]
fn refuses_a_manifest_naming_files_the_package_lacks() {
    let without_page = document_listing(
        &["assets/icon.png", "cm-plugin.json", "plugin.wasm"],
        |_| {},
    );
    let error = read(&manifest_value(), &without_page).expect_err("refused");
    assert_eq!(error.param("reason"), Some("missing_file"));
    let without_component = document_listing(
        &["assets/icon.png", "cm-plugin.json", "ui/index.html"],
        |_| {},
    );
    assert!(read(&manifest_value(), &without_component).is_err());
    let mut outside = manifest_value();
    outside["ui"]["placements"][0]["entry"] = json!("assets/page.html");
    let listed = document_listing(
        &[
            "assets/icon.png",
            "assets/page.html",
            "cm-plugin.json",
            "plugin.wasm",
        ],
        |_| {},
    );
    assert!(read(&outside, &listed).is_err());
    let mut twice = manifest_value();
    let page = twice["ui"]["placements"][0].clone();
    twice["ui"]["placements"] = json!([page.clone(), page]);
    assert!(read(&twice, &document_listing(FILES, |_| {})).is_err());
}

#[test]
fn finds_a_native_plugins_program_for_each_target() {
    let mut manifest = manifest_value();
    manifest["native"] = json!(true);
    let files = [
        "assets/icon.png",
        "bin/aarch64-apple-darwin/weather_helper",
        "bin/x86_64-pc-windows-msvc/weather_helper.exe",
        "cm-plugin.json",
        "ui/index.html",
    ];
    let document = document_listing(&files, |document| {
        document["native"] = json!(true);
        document["developer"]["tier"] = json!("official");
        document["targets"] = json!(["aarch64-apple-darwin", "x86_64-pc-windows-msvc"]);
    });
    let read_one = read(&manifest, &document).expect("read");
    assert_eq!(
        runnable(&read_one, Some("x86_64-pc-windows-msvc")).as_deref(),
        Some("bin/x86_64-pc-windows-msvc/weather_helper.exe")
    );
    assert_eq!(runnable(&read_one, None), None);
    assert_eq!(
        program_path("aarch64-apple-darwin", "a"),
        "bin/aarch64-apple-darwin/a"
    );
    let missing = document_listing(&files[..2], |document| {
        document["native"] = json!(true);
        document["developer"]["tier"] = json!("official");
        document["targets"] = json!(["aarch64-apple-darwin", "x86_64-pc-windows-msvc"]);
    });
    assert!(read(&manifest, &missing).is_err());
}

#[test]
fn account_files_live_under_account() {
    let mut manifest = manifest_value();
    manifest["kind"] = json!("account");
    manifest["account"] =
        json!({"skills": ["skills/forecast/SKILL.md"], "commands": ["commands/weather.md"]});
    let mut files = FILES.to_vec();
    files.extend([
        "account/commands/weather.md",
        "account/skills/forecast/SKILL.md",
    ]);
    let document = document_listing(&files, |document| document["kind"] = json!("account"));
    let read_one = read(&manifest, &document).expect("read");
    assert_eq!(
        read_one.account_files(),
        [
            "account/skills/forecast/SKILL.md",
            "account/commands/weather.md"
        ]
    );
    let lacking = document_listing(FILES, |document| document["kind"] = json!("account"));
    assert!(read(&manifest, &lacking).is_err());
}

#[test]
fn picks_the_nearest_language() {
    let texts = [
        ("zh-TW".to_owned(), "繁".to_owned()),
        ("ja".to_owned(), "日".to_owned()),
    ]
    .into_iter()
    .collect();
    assert_eq!(pick(&texts, Language::ZhCn), Some("繁"));
    assert_eq!(pick(&texts, Language::Ja), Some("日"));
    assert_eq!(pick(&texts, Language::En), Some("日"));
    assert_eq!(pick(&Default::default(), Language::En), None);
}
