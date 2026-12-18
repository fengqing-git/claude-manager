use std::sync::Arc;

use cm_model::InstanceId;
use cm_proto::{ErrorCode, Event, PluginPhase, PluginState};
use serde_json::json;
use tokio::sync::Notify;

use crate::plugins::SignedFile;
use crate::plugins::install::ports::{Program, RunState};
use crate::plugins::install::service::guard;
use crate::plugins::install::testing::{Harness, ID, Package, SLUG, eventually, tier};

/// A change that spoils a package, with the reason it is refused for.
type Spoiled = (&'static str, fn(&mut Package));

fn reason(error: &cm_proto::ApiError) -> Option<&str> {
    assert_eq!(error.code, ErrorCode::PluginPackageInvalid, "{error:?}");
    error.param("reason")
}

/// Nothing of the plugin is on disk or in the list.
fn nothing_installed(harness: &Harness) {
    assert!(
        !harness.plugins().join(ID).exists(),
        "{:?}",
        Harness::tree(&harness.plugins())
    );
    assert!(Harness::tree(&harness.plugins().join(".staging")).is_empty());
    assert!(harness.installer.view().plugins.is_empty());
}

#[tokio::test]
async fn installs_a_package_whole_and_starts_it() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let mut events = harness.events.subscribe();
    harness.install(Vec::new()).await.expect("installed");

    let release = harness.release("1.2.0+1");
    assert_eq!(
        Harness::tree(&release),
        [
            ".cm-component.cwasm",
            ".cm-package.json",
            "assets/",
            "assets/icon.png",
            "cm-plugin.json",
            "plugin.wasm",
            "ui/",
            "ui/app.js",
            "ui/index.html",
        ]
    );
    assert!(harness.data().is_dir());
    let launch = harness.runner.last_start().expect("started");
    assert_eq!(launch.id, ID);
    assert_eq!(launch.name, "Weather Helper");
    assert_eq!(launch.version, "1.2.0");
    assert_eq!(
        launch.program,
        Program::Wasm {
            component: release.join(".cm-component.cwasm")
        }
    );
    assert_eq!(
        launch.permissions,
        ["chat.send", "storage", "network", "ui"]
    );
    assert_eq!(launch.domains, ["api.open-meteo.com"]);
    assert_eq!(launch.pages, ["main"]);
    assert_eq!(launch.data, harness.data());
    assert_eq!(
        *guard(&harness.store.installed),
        [(SLUG.to_owned(), "1.2.0".to_owned())]
    );

    let view = harness.installer.view();
    let plugin = &view.plugins[0];
    assert_eq!(
        (plugin.name.as_str(), plugin.version.as_str(), plugin.build),
        ("Weather Helper", "1.2.0", 1)
    );
    assert_eq!(plugin.state, PluginState::Running);
    assert_eq!(plugin.placements[0].title, "Weather");

    let mut phases = Vec::new();
    let mut changed = false;
    while let Ok(event) = events.try_recv() {
        match event {
            Event::PluginProgress(progress) if phases.last() != Some(&progress.phase) => {
                phases.push(progress.phase)
            }
            Event::PluginsChanged(_) => changed = true,
            _ => {}
        }
    }
    assert_eq!(
        phases,
        [
            PluginPhase::Downloading,
            PluginPhase::Verifying,
            PluginPhase::Unpacking,
            PluginPhase::Preparing,
            PluginPhase::Starting,
        ]
    );
    assert!(changed);
    assert!(Harness::tree(&harness.plugins().join(".downloads")).is_empty());

    let state = std::fs::read_to_string(harness.plugins().join("installed.json")).unwrap();
    assert!(state.contains(ID), "the list is written down");
}

#[tokio::test]
async fn installs_only_the_package_that_was_shown() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let error = harness
        .installer
        .install(SLUG, "0000", Vec::new())
        .await
        .expect_err("stale");
    assert_eq!(error.code, ErrorCode::Conflict);
    let error = harness
        .installer
        .install("no-such-plugin", "0000", Vec::new())
        .await
        .expect_err("missing");
    assert_eq!(error.code, ErrorCode::NotFound);
    let accounts = vec![InstanceId::generate()];
    let error = harness
        .install(accounts)
        .await
        .expect_err("an app-level plugin");
    assert_eq!(error.param("field"), Some("accounts"));
    nothing_installed(&harness);

    harness
        .store
        .publish(&Package::new("1.2.0", 1).account_level());
    let error = harness
        .install(Vec::new())
        .await
        .expect_err("an account-level plugin");
    assert_eq!(error.param("field"), Some("accounts"));
    let account = InstanceId::generate();
    harness
        .install(vec![account, account])
        .await
        .expect("installed");
    assert_eq!(harness.runner.last_start().unwrap().accounts, [account]);
    let again = harness
        .install(vec![account])
        .await
        .expect_err("installed already");
    assert_eq!(again.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn refuses_a_zip_that_is_not_the_signed_one() {
    let harness = Harness::new().await;
    let sealed = harness.store.publish(&Package::new("1.2.0", 1));
    let mut other = sealed.zip.clone();
    *other.last_mut().unwrap() ^= 1;
    *guard(&harness.store.swapped) = Some(other);
    let error = harness.install(Vec::new()).await.expect_err("refused");
    assert_eq!(reason(&error), Some("differs"));
    nothing_installed(&harness);
}

#[tokio::test]
async fn refuses_files_that_differ_from_the_signed_list() {
    let cases: [Spoiled; 3] = [
        ("differs", |package| {
            let sealed = package.seal();
            let mut files: Vec<serde_json::Value> = sealed
                .package
                .document
                .files
                .iter()
                .map(|file| json!({"path": file.path, "size": file.size, "sha256": file.sha256}))
                .collect();
            files[0]["sha256"] = json!("0".repeat(64));
            package.document["files"] = json!(files);
        }),
        ("unexpected_file", |package| {
            let sealed = package.seal();
            let listed: Vec<serde_json::Value> = sealed
                .package
                .document
                .files
                .iter()
                .filter(|file| file.path != "ui/app.js")
                .map(|file| json!({"path": file.path, "size": file.size, "sha256": file.sha256}))
                .collect();
            package.document["files"] = json!(listed);
        }),
        ("missing_file", |package| {
            let sealed = package.seal();
            let mut listed: Vec<serde_json::Value> = sealed
                .package
                .document
                .files
                .iter()
                .map(|file| json!({"path": file.path, "size": file.size, "sha256": file.sha256}))
                .collect();
            listed.push(json!({"path": "ui/zz.js", "size": 1, "sha256": "0".repeat(64)}));
            package.document["files"] = json!(listed);
        }),
    ];
    for (expected, edit) in cases {
        let harness = Harness::new().await;
        let mut package = Package::new("1.2.0", 1);
        edit(&mut package);
        harness.store.publish(&package);
        let error = harness.install(Vec::new()).await.expect_err(expected);
        assert_eq!(reason(&error), Some(expected));
        nothing_installed(&harness);
    }
}

#[tokio::test]
async fn refuses_links_and_names_that_reach_outside() {
    let cases: [Spoiled; 4] = [
        ("bad_path", |package| {
            package.extra.push(("../escape.js".into(), b"x".to_vec()))
        }),
        ("bad_path", |package| {
            package
                .extra
                .push(("ui/../../escape.js".into(), b"x".to_vec()))
        }),
        ("unexpected_file", |package| {
            package.extra.push(("ui/extra.js".into(), b"x".to_vec()))
        }),
        ("link", |package| {
            package
                .links
                .push(("ui/link.js".into(), "/etc/passwd".into()))
        }),
    ];
    for (expected, edit) in cases {
        let harness = Harness::new().await;
        let mut package = Package::new("1.2.0", 1);
        edit(&mut package);
        harness.store.publish(&package);
        let error = harness.install(Vec::new()).await.expect_err(expected);
        assert_eq!(reason(&error), Some(expected));
        nothing_installed(&harness);
        assert!(!harness.folder.path().join("escape.js").exists());
        assert!(!harness.plugins().join("escape.js").exists());
    }
}

#[tokio::test]
async fn runs_programs_only_from_official_publishers() {
    let harness = Harness::new().await;
    let mut package = Package::new("1.2.0", 1);
    package.manifest["native"] = json!(true);
    package.document["native"] = json!(true);
    package.document["targets"] = json!(["aarch64-apple-darwin"]);
    package.files.retain(|(path, _)| path != "plugin.wasm");
    package.files.push((
        "bin/aarch64-apple-darwin/weather_helper".into(),
        b"#!program".to_vec(),
    ));
    harness.store.publish(&package);
    let error = harness
        .install(Vec::new())
        .await
        .expect_err("a partner's program");
    assert_eq!(reason(&error), Some("native_not_allowed"));
    nothing_installed(&harness);

    tier(&mut package.document, "official");
    harness.store.publish(&package);
    harness
        .install(Vec::new())
        .await
        .expect("an official program");
    let program = harness
        .release("1.2.0+1")
        .join("bin/aarch64-apple-darwin/weather_helper");
    assert_eq!(
        harness.runner.last_start().unwrap().program,
        Program::Native {
            executable: program.clone(),
            signed: SignedFile::of(b"#!program"),
        }
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&program).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700, "runnable by its owner only");
    }
}

#[tokio::test]
async fn stopping_an_install_leaves_nothing() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let hold = Arc::new(Notify::new());
    *guard(&harness.store.hold) = Some(Arc::clone(&hold));
    let installer = Arc::clone(&harness.installer);
    let sha = harness.store.package_now().document.package.sha256;
    let install = tokio::spawn(async move { installer.install(SLUG, &sha, Vec::new()).await });
    eventually(|| harness.installer.is_working(SLUG)).await;
    let busy = harness
        .install(Vec::new())
        .await
        .expect_err("one at a time");
    assert_eq!(busy.code, ErrorCode::Busy);
    harness.installer.cancel(SLUG);
    let error = install.await.unwrap().expect_err("cancelled");
    assert_eq!(error.code, ErrorCode::Cancelled);
    nothing_installed(&harness);
    assert!(harness.runner.last_start().is_none());
}

#[tokio::test]
async fn a_plugin_that_does_not_start_is_not_installed() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    guard(&harness.runner.broken).insert("1.2.0".into());
    let error = harness
        .install(Vec::new())
        .await
        .expect_err("did not start");
    assert_eq!(error.code, ErrorCode::PluginStartFailed);
    assert_eq!(harness.runner.state(ID), Some(RunState::Stopped));
    nothing_installed(&harness);
    assert!(guard(&harness.store.installed).is_empty());

    *guard(&harness.runner.broken) = Default::default();
    *guard(&harness.compiler.fails) = true;
    let error = harness
        .install(Vec::new())
        .await
        .expect_err("did not compile");
    assert_eq!(error.code, ErrorCode::PluginStartFailed);
    nothing_installed(&harness);
}

#[tokio::test]
async fn refuses_what_the_blocklist_names() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    harness
        .store
        .block(Some("1.2.0"), cm_proto::PluginBlockAction::Disable);
    let error = harness.install(Vec::new()).await.expect_err("blocked");
    assert_eq!(error.code, ErrorCode::PluginBlocked);
    nothing_installed(&harness);
}

/// Begins an install in the background that waits for `hold` on its way.
fn install_held(harness: &Harness) -> tokio::task::JoinHandle<Result<(), cm_proto::ApiError>> {
    let installer = Arc::clone(&harness.installer);
    let sha = harness.store.package_now().document.package.sha256;
    tokio::spawn(async move { installer.install(SLUG, &sha, Vec::new()).await })
}

#[tokio::test]
async fn does_not_start_what_the_blocklist_named_while_it_downloaded() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let hold = Arc::new(Notify::new());
    *guard(&harness.store.hold) = Some(Arc::clone(&hold));
    let install = install_held(&harness);
    let downloads = harness.plugins().join(".downloads");
    eventually(|| {
        Harness::tree(&downloads)
            .iter()
            .any(|path| path.ends_with("part"))
    })
    .await;
    harness
        .store
        .block(None, cm_proto::PluginBlockAction::Disable);
    harness.installer.apply_blocklist().await;
    hold.notify_one();
    let error = install.await.unwrap().expect_err("blocked");
    assert_eq!(error.code, ErrorCode::PluginBlocked);
    assert!(harness.runner.last_start().is_none());
    nothing_installed(&harness);
}

#[tokio::test]
async fn stops_what_the_blocklist_named_while_it_started() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let hold = Arc::new(Notify::new());
    *guard(&harness.runner.hold) = Some(Arc::clone(&hold));
    let install = install_held(&harness);
    eventually(|| harness.runner.last_start().is_some()).await;
    harness
        .store
        .block(None, cm_proto::PluginBlockAction::Disable);
    harness.installer.apply_blocklist().await;
    hold.notify_one();
    install.await.unwrap().expect("installed");
    eventually(|| harness.runner.state(ID) == Some(RunState::Stopped)).await;
    assert!(harness.installer.view().plugins[0].blocked.is_some());
}

/// The folders picked in the install panel are readable from before it starts, so the plugin may
/// open a conversation in one as soon as it runs; then its record keeps them. One that does not
/// start leaves none behind.
#[tokio::test]
async fn the_folders_picked_at_install_are_there_while_it_starts() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    let package = harness.store.package_now().document.package.sha256;
    let folders = vec!["/Users/me/work/app".to_owned()];
    let hold = Arc::new(Notify::new());
    *guard(&harness.runner.hold) = Some(Arc::clone(&hold));
    let installing = harness
        .installer
        .install_with(SLUG, &package, Vec::new(), folders.clone());
    let starting = async {
        eventually(|| harness.runner.last_start().is_some()).await;
        assert_eq!(harness.installer.folders_of(ID), folders, "while it starts");
        hold.notify_one();
    };
    let (installed, ()) = tokio::join!(installing, starting);
    installed.expect("installed");
    assert_eq!(harness.installer.folders_of(ID), folders);
    assert_eq!(harness.installer.view().plugins[0].folders, folders);
}

#[tokio::test]
async fn a_plugin_that_does_not_start_keeps_no_picked_folders() {
    let harness = Harness::new().await;
    harness.store.publish(&Package::new("1.2.0", 1));
    guard(&harness.runner.broken).insert("1.2.0".to_owned());
    let package = harness.store.package_now().document.package.sha256;
    let folders = vec!["/Users/me/work/app".to_owned()];
    harness
        .installer
        .install_with(SLUG, &package, Vec::new(), folders)
        .await
        .unwrap_err();
    assert!(harness.installer.folders_of(ID).is_empty());
}
