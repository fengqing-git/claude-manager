use std::sync::Arc;
use std::time::Duration;

use cm_model::Language;
use cm_proto::Event;
use serde_json::json;
use tokio::sync::watch;

use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{Harness, ID, Package};

const NAMES: [(Language, &str); 4] = [
    (Language::ZhTw, "天氣小幫手"),
    (Language::ZhCn, "天气小帮手"),
    (Language::En, "Weather Buddy"),
    (Language::Ja, "お天気ヘルパー"),
];

/// A package whose manifest names it in every language, and `Weather Helper` for the rest.
fn named() -> Package {
    let mut package = Package::new("1.2.0", 1);
    package.manifest["names"] = NAMES
        .iter()
        .map(|(language, name)| (language.as_str().to_owned(), json!(name)))
        .collect();
    package
}

async fn installed(package: &Package) -> Harness {
    let harness = Harness::new().await;
    harness.store.publish(package);
    harness.install(Vec::new()).await.expect("installed");
    harness
}

#[tokio::test]
async fn names_plugins_in_the_apps_language() {
    let harness = installed(&named()).await;
    for (language, name) in NAMES {
        *guard(&harness.language) = language;
        assert_eq!(harness.installer.view().plugins[0].name, name, "{language}");
    }
    // What runs names its notifications in the language of the moment.
    let launch = harness.runner.last_start().expect("started");
    assert_eq!(launch.name, "Weather Helper");
    assert_eq!(launch.names["zh-CN"], "天气小帮手");

    harness.installer.uninstall(ID).await.expect("removed");
    for (language, name) in NAMES {
        *guard(&harness.language) = language;
        assert_eq!(harness.installer.view().removed[0].name, name, "{language}");
    }
}

#[tokio::test]
async fn without_names_every_language_reads_its_name() {
    let harness = installed(&Package::new("1.2.0", 1)).await;
    for (language, _) in NAMES {
        *guard(&harness.language) = language;
        assert_eq!(harness.installer.view().plugins[0].name, "Weather Helper");
    }
}

#[tokio::test]
async fn a_release_that_cant_be_read_is_named_as_its_record_kept_it() {
    let harness = installed(&named()).await;
    std::fs::remove_file(harness.release("1.2.0+1").join("cm-plugin.json")).unwrap();
    let harness = harness.restart().await;
    for (language, name) in NAMES {
        *guard(&harness.language) = language;
        let plugin = &harness.installer.view().plugins[0];
        assert!(plugin.placements.is_empty(), "its release was not read");
        assert_eq!(plugin.name, name, "{language}");
    }
}

#[tokio::test]
async fn the_app_hears_the_names_again_when_its_language_changes() {
    let harness = installed(&named()).await;
    let (preferences, changes) = watch::channel(0_u32);
    let follower = tokio::spawn(Arc::clone(&harness.installer).follow_language(changes));
    tokio::task::yield_now().await;
    let mut events = harness.events.subscribe();

    // Another preference changing says nothing.
    preferences.send_replace(1);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(events.try_recv().is_err());

    *guard(&harness.language) = Language::ZhCn;
    preferences.send_replace(2);
    let changed = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(Event::PluginsChanged(list)) = events.recv().await {
                return list;
            }
        }
    })
    .await
    .expect("told");
    assert_eq!(changed.plugins[0].name, "天气小帮手");
    follower.abort();
}
