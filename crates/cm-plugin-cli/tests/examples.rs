//! Checks the SDK's examples and packs them twice each, as a developer would. Packing needs Rust
//! 1.100.1 with `wasm32-wasip3`, Node.js, and the network the first time, so it runs only when
//! asked: `cargo test -p cm-plugin-cli -- --ignored --test-threads=1`.

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use cm_plugin_cli::report::{Artifact, Entry};
use cm_plugin_cli::{Lang, Options, Outcome, Report, privacy};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn pack(example: &str, out: &Path) -> Report {
    let options = Options {
        sdk: Some(repo().join("sdk")),
        target_dir: Some(
            Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join("examples")
                .join(example),
        ),
        out: Some(out.to_path_buf()),
        ..Options::default()
    };
    let report = cm_plugin_cli::pack(&repo().join("sdk/examples").join(example), &options);
    assert_eq!(
        report.outcome(),
        Outcome::Ok,
        "{:#}",
        report.to_json(Lang::En)
    );
    let private: Vec<_> = report
        .findings
        .iter()
        .filter(|finding| finding.code == "private_path")
        .collect();
    assert!(private.is_empty(), "{private:?}");
    report
}

fn package(report: &Report) -> &Artifact {
    report
        .artifacts
        .iter()
        .find(|artifact| artifact.kind == "package")
        .expect("a package")
}

/// The files of the package but `plugin.wasm`, with their SHA-256.
fn other_files(report: &Report) -> Vec<Entry> {
    let files = package(report).files.clone().expect("the files of the zip");
    files
        .into_iter()
        .filter(|entry| entry.path != "plugin.wasm")
        .collect()
}

/// Neither the home folder nor the user name is in any file of the package.
fn assert_nothing_private(package: &Path) {
    let mut archive = zip::ZipArchive::new(fs::File::open(package).expect("open")).expect("zip");
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("entry");
        let name = entry.name().expect("name").into_owned();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).expect("read");
        let found = privacy::scan(&name, &bytes);
        assert!(found.is_empty(), "{name}: {found:?}");
    }
}

#[test]
fn the_examples_pass_the_check() {
    let options = Options {
        sdk: Some(repo().join("sdk")),
        ..Options::default()
    };
    for example in ["quota-alerts", "account-activity"] {
        let report = cm_plugin_cli::check(&repo().join("sdk/examples").join(example), &options);
        assert_eq!(
            report.outcome(),
            Outcome::Ok,
            "{example} {:#}",
            report.to_json(Lang::En)
        );
    }
}

#[test]
#[ignore = "needs Rust 1.100.1 with wasm32-wasip3, Node.js, and the network the first time"]
fn the_rust_example_packs_to_the_same_zip_twice() {
    let (one, two) = (
        tempfile::tempdir().expect("dir"),
        tempfile::tempdir().expect("dir"),
    );
    let first = pack("quota-alerts", one.path());
    let second = pack("quota-alerts", two.path());
    assert_eq!(package(&first).sha256, package(&second).sha256);
    assert_nothing_private(&package(&first).file);
}

#[test]
#[ignore = "needs Rust 1.100.1 with wasm32-wasip3, Node.js, and the network the first time"]
fn the_typescript_example_packs_the_same_files_twice() {
    let (one, two) = (
        tempfile::tempdir().expect("dir"),
        tempfile::tempdir().expect("dir"),
    );
    let first = pack("account-activity", one.path());
    let second = pack("account-activity", two.path());
    // QuickJS's snapshot makes plugin.wasm differ from build to build.
    assert_eq!(other_files(&first), other_files(&second));
    assert_nothing_private(&package(&first).file);
}
