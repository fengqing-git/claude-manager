use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{ErrorCode, PluginBlockAction};

use super::read_listed;
use crate::plugins::install::testing::{Harness, ID, Package, SLUG};

async fn installed() -> Harness {
    let harness = Harness::new().await;
    let mut package = Package::new("1.2.0", 1);
    package.files.push(("ui/style.CSS".into(), b"p{}".to_vec()));
    package
        .files
        .push(("ui/notes.md".into(), b"# notes".to_vec()));
    package
        .files
        .push(("assets/shot.png".into(), b"png".to_vec()));
    harness.store.publish(&package);
    harness.install(Vec::new()).await.expect("installed");
    harness
}

fn not_found(error: &cm_proto::ApiError) {
    assert_eq!(error.code, ErrorCode::NotFound, "{error:?}");
    assert_eq!(error.param("what"), Some("file"));
}

#[tokio::test]
async fn serves_the_listed_files_of_the_pages() {
    let harness = installed().await;
    let page = harness
        .installer
        .ui_file(SLUG, "ui/index.html")
        .await
        .expect("served");
    assert_eq!(page.content_type, "text/html; charset=utf-8");
    assert_eq!(
        STANDARD.decode(page.base64).unwrap(),
        b"<!doctype html><p>Weather</p>"
    );
    let script = harness
        .installer
        .ui_file(SLUG, "ui/app.js")
        .await
        .expect("served");
    assert_eq!(script.content_type, "text/javascript; charset=utf-8");
    let style = harness
        .installer
        .ui_file(SLUG, "ui/style.CSS")
        .await
        .expect("served");
    assert_eq!(style.content_type, "text/css; charset=utf-8");

    let icon = harness.installer.icon(ID).await.expect("an icon");
    assert_eq!(
        icon.data_url,
        format!("data:image/png;base64,{}", STANDARD.encode(b"\x89PNG icon"))
    );
}

#[tokio::test]
async fn anything_else_is_not_found() {
    let harness = installed().await;
    for path in [
        "ui/missing.js",
        "ui/notes.md",
        "assets/shot.png",
        "cm-plugin.json",
        "ui/../cm-plugin.json",
        "ui/.cm-package.json",
        "/etc/passwd",
        "ui\\index.html",
        "ui",
    ] {
        let error = harness.installer.ui_file(SLUG, path).await.expect_err(path);
        not_found(&error);
    }
    not_found(
        &harness
            .installer
            .ui_file("other-plugin", "ui/index.html")
            .await
            .expect_err("not installed"),
    );

    harness.installer.set_enabled(ID, false).await.unwrap();
    not_found(
        &harness
            .installer
            .ui_file(SLUG, "ui/index.html")
            .await
            .expect_err("off"),
    );
    harness.installer.set_enabled(ID, true).await.unwrap();
    harness.store.block(None, PluginBlockAction::Disable);
    not_found(
        &harness
            .installer
            .ui_file(SLUG, "ui/index.html")
            .await
            .expect_err("blocked"),
    );
}

#[tokio::test]
async fn files_changed_on_disk_are_not_served() {
    let harness = installed().await;
    let release = harness.release("1.2.0+1");
    std::fs::write(release.join("ui/app.js"), b"console.log('changed')").unwrap();
    not_found(
        &harness
            .installer
            .ui_file(SLUG, "ui/app.js")
            .await
            .expect_err("changed"),
    );
    #[cfg(unix)]
    {
        let secret = harness.folder.path().join("secret.html");
        std::fs::write(&secret, b"<!doctype html><p>Weather</p>").unwrap();
        std::fs::remove_file(release.join("ui/index.html")).unwrap();
        std::os::unix::fs::symlink(&secret, release.join("ui/index.html")).unwrap();
        not_found(
            &harness
                .installer
                .ui_file(SLUG, "ui/index.html")
                .await
                .expect_err("a link"),
        );

        std::fs::rename(release.join("ui"), harness.folder.path().join("ui-moved")).unwrap();
        std::os::unix::fs::symlink(harness.folder.path().join("ui-moved"), release.join("ui"))
            .unwrap();
        not_found(
            &harness
                .installer
                .ui_file(SLUG, "ui/style.CSS")
                .await
                .expect_err("a linked folder"),
        );
    }
}

#[test]
fn reads_only_exactly_the_signed_bytes() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::create_dir(folder.path().join("ui")).unwrap();
    std::fs::write(folder.path().join("ui/a.js"), b"abc").unwrap();
    let sha = crate::plugins::install::unpack::hex(&<sha2::Sha256 as sha2::Digest>::digest(b"abc"));
    assert_eq!(
        read_listed(folder.path(), "ui/a.js", 3, &sha).unwrap(),
        b"abc"
    );
    assert!(read_listed(folder.path(), "ui/a.js", 2, &sha).is_err());
    assert!(read_listed(folder.path(), "ui/a.js", 3, &"0".repeat(64)).is_err());
    assert!(read_listed(folder.path(), "ui/../ui/a.js", 3, &sha).is_err());
    assert!(read_listed(folder.path(), "ui", 0, &sha).is_err());
}
