use std::fs;
use std::path::Path;

use crate::report::{Finding, Report, Severity};
use crate::{Lang, Options, png, toolchain};

const MANIFEST: &str = r#"{
  "schema": 1,
  "name": "Icon Test",
  "slug": "icon-test",
  "version": "1.0.0",
  "kind": "app",
  "language": "typescript",
  "api": "1",
  "summary": { "zh-TW": "測試", "zh-CN": "测试", "en": "A test", "ja": "テスト" },
  "icon": "assets/icon.png",
  "categories": ["developer-tools"],
  "build": { "typescript": { "entry": "src/main.ts" } },
  "minApp": "0.1.70"
}"#;

fn write(root: &Path, path: &str, bytes: &[u8]) {
    let full = root.join(path);
    fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
    fs::write(full, bytes).expect("write");
}

/// `check` on a plugin whose manifest is valid, with these files besides it.
fn check(files: &[(&str, &[u8])]) -> Report {
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), "cm-plugin.json", MANIFEST.as_bytes());
    for (path, bytes) in files {
        write(dir.path(), path, bytes);
    }
    let report = crate::check(dir.path(), &Options::default());
    assert!(report.plugin.is_some(), "{:?}", report.findings);
    report
}

fn icon_findings(icon: &[u8]) -> Vec<Finding> {
    check(&[("assets/icon.png", icon)])
        .findings
        .into_iter()
        .filter(|finding| finding.path.as_deref() == Some("/icon"))
        .collect()
}

#[test]
fn a_png_icon_must_be_1024_square() {
    assert_eq!(icon_findings(&png::header(1024, 1024)), Vec::new());
    assert_eq!(
        icon_findings(&png::header(512, 512)),
        [Finding::error("icon_size")
            .file("assets/icon.png")
            .path("/icon")
            .arg("found", "512 × 512")
            .arg("size", "1024")]
    );
    assert_eq!(
        icon_findings(b"GIF89a"),
        [Finding::error("icon_not_png")
            .file("assets/icon.png")
            .path("/icon")]
    );
}

#[test]
fn compiled_files_the_package_would_carry_are_named() {
    let icon = png::header(1024, 1024);
    let report = check(&[
        ("assets/icon.png", &icon),
        ("ui/engine.wasm", b"\0asm"),
        ("src/helper.wasm", b"\0asm"),
    ]);
    let warned: Vec<&Finding> = report
        .findings
        .iter()
        .filter(|finding| finding.code == "compiled_left_out")
        .collect();
    assert_eq!(
        warned,
        [&Finding::new("compiled_left_out", Severity::Warning).file("ui/engine.wasm")]
    );
    for path in ["src/helper.wasm", "ui/engine.wasm"] {
        assert!(report.left_out.iter().any(|left| left == path), "{path}");
    }
}

#[test]
fn a_toolchain_file_is_refused_with_why_and_what_to_do() {
    let refused = |report: Report| -> Vec<Finding> {
        report
            .findings
            .into_iter()
            .filter(|finding| finding.code == "rust_toolchain_file")
            .collect()
    };
    assert_eq!(refused(check(&[])), Vec::new());
    for name in ["rust-toolchain.toml", "rust-toolchain"] {
        let found = refused(check(&[(name, b"nightly\n")]));
        assert_eq!(
            found,
            [Finding::error("rust_toolchain_file")
                .file(name)
                .arg("rust", toolchain::RUST)]
        );
        for (lang, store, remove) in [
            (Lang::En, "the store refuses", "Remove it"),
            (Lang::ZhTw, "商店會退回", "請刪除它"),
            (Lang::ZhCn, "商店会退回", "请删除它"),
        ] {
            let message = found[0].message(lang);
            let instead = format!("rustup override set {}", toolchain::RUST);
            for part in [name, store, remove, &instead] {
                assert!(message.contains(part), "{part}: {message}");
            }
        }
    }
}

#[test]
fn a_manifest_one_folder_down_is_pointed_at() {
    let dir = tempfile::tempdir().expect("dir");
    write(dir.path(), "plugin/cm-plugin.json", MANIFEST.as_bytes());
    let report = crate::check(dir.path(), &Options::default());
    assert_eq!(
        report.findings,
        [Finding::error("no_manifest")
            .file("cm-plugin.json")
            .path("")
            .arg("found", "plugin/cm-plugin.json")]
    );
}
