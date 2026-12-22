//! `cm-plugin source`: the source zip to submit, `<slug>-<version>-source.zip`. It holds the
//! plugin's files without build output, downloaded dependencies, compiled or hidden files and,
//! with `--sdk`, the SDK in `cm-sdk/`, so that it builds by itself. It is never made of a folder
//! that is no plugin's (the root, the home folder or above it, the system's), nor while a file
//! that looks like a secret is in the folder.

use std::path::Path;

use crate::check::Checked;
use crate::folder;
use crate::report::{Finding, Report};
use crate::zip;

/// The system's folders, with everything in them.
#[cfg(unix)]
const SYSTEM: [&str; 16] = [
    "/System",
    "/Library",
    "/Applications",
    "/usr",
    "/bin",
    "/sbin",
    "/etc",
    "/dev",
    "/private/etc",
    "/boot",
    "/lib",
    "/lib64",
    "/proc",
    "/sys",
    "/run",
    "/root",
];
/// Folders that hold others' folders: only themselves.
#[cfg(unix)]
const CONTAINERS: [&str; 12] = [
    "/Users",
    "/Volumes",
    "/private",
    "/var",
    "/private/var",
    "/tmp",
    "/private/tmp",
    "/home",
    "/opt",
    "/mnt",
    "/media",
    "/srv",
];
#[cfg(windows)]
const SYSTEM: [&str; 4] = [
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
];
#[cfg(windows)]
const CONTAINERS: [&str; 1] = ["users"];

/// Why `folder` can never be a plugin's to send, as `unsendable_folder`'s `reason`: `root`,
/// `home` (the home folder or one above it) or `system`. `home` is the system's when `None`.
pub fn unsendable(folder: &Path, home: Option<&Path>) -> Option<&'static str> {
    let folder = std::fs::canonicalize(folder).ok()?;
    let home = home
        .map(Path::to_path_buf)
        .or_else(std::env::home_dir)
        .and_then(|home| std::fs::canonicalize(home).ok());
    if folder.parent().is_none() {
        return Some("root");
    }
    if home.is_some_and(|home| home.starts_with(&folder)) {
        return Some("home");
    }
    is_system(&folder).then_some("system")
}

#[cfg(unix)]
fn is_system(folder: &Path) -> bool {
    SYSTEM.iter().any(|system| folder.starts_with(system))
        || CONTAINERS
            .iter()
            .any(|container| folder == Path::new(container))
}

#[cfg(windows)]
fn is_system(folder: &Path) -> bool {
    let names: Vec<String> = folder
        .components()
        .filter_map(|part| match part {
            std::path::Component::Normal(name) => Some(name.to_string_lossy().to_lowercase()),
            _ => None,
        })
        .collect();
    match names.as_slice() {
        [] => true,
        [first, rest @ ..] => {
            SYSTEM.contains(&first.as_str())
                || (rest.is_empty() && CONTAINERS.contains(&first.as_str()))
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn is_system(_folder: &Path) -> bool {
    false
}

/// The finding for a folder [`unsendable`] refuses.
pub fn unsendable_finding(folder: &Path, reason: &str) -> Finding {
    Finding::error("unsendable_folder")
        .arg("folder", folder.display().to_string())
        .arg("reason", reason)
}

/// Every file of the folder that looks like a secret, as an error naming it.
pub fn secret_findings(checked: &Checked, report: &mut Report) {
    for path in &checked.listing.secrets {
        report
            .findings
            .push(Finding::error("secret_file").file(path.clone()));
    }
}

/// Zips the staged source into `out`, refusing a zip larger than `max_bytes` (at most
/// [`folder::MAX_SOURCE_ZIP`]); false when it could not.
pub fn run(checked: &Checked, out: &Path, max_bytes: u64, report: &mut Report) -> bool {
    let (Some(manifest), Some(staged)) = (&checked.manifest, &checked.staged) else {
        return false;
    };
    let zip = match zip::write(&staged.paths(), |path| staged.read(path)) {
        Ok(zip) => zip,
        Err(error) => {
            report.fail(
                Finding::error("unreadable_file").arg("error", error.to_string()),
                None,
            );
            return false;
        }
    };
    let max_bytes = max_bytes.min(folder::MAX_SOURCE_ZIP);
    if zip.bytes.len() as u64 > max_bytes {
        report.findings.push(
            Finding::error("too_large")
                .arg("bytes", zip.bytes.len().to_string())
                .arg("max_bytes", max_bytes.to_string()),
        );
        return false;
    }
    let file = out.join(format!("{}-{}-source.zip", manifest.slug, manifest.version));
    match zip.save(&file, "source") {
        Ok(artifact) => {
            report.artifacts.push(artifact);
            true
        }
        Err(error) => {
            report.fail(
                Finding::error("unwritable_folder")
                    .arg("folder", out.display().to_string())
                    .arg("error", error.to_string()),
                None,
            );
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::{Options, Outcome};

    const MANIFEST: &str = r#"{
  "schema": 1,
  "name": "Weather Helper",
  "slug": "weather-helper",
  "version": "1.0.0",
  "kind": "app",
  "language": "rust",
  "api": "1",
  "summary": { "zh-TW": "天氣", "zh-CN": "天气", "en": "Weather", "ja": "天気" },
  "icon": "assets/icon.svg",
  "categories": ["productivity"],
  "build": { "rust": { "package": "weather-helper" } },
  "minApp": "0.1.70"
}"#;

    /// A plugin folder `source` takes, in `home`.
    fn plugin(home: &Path) -> PathBuf {
        let root = home.join("code").join("weather-helper");
        for (path, text) in [
            ("cm-plugin.json", MANIFEST),
            (
                "Cargo.toml",
                "[package]\nname = \"weather-helper\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[workspace]\n",
            ),
            (
                "Cargo.lock",
                "version = 4\n\n[[package]]\nname = \"weather-helper\"\nversion = \"0.1.0\"\n",
            ),
            ("src/lib.rs", "pub fn hello() {}\n"),
            (
                "assets/icon.svg",
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1 1"><rect width="1" height="1"/></svg>"#,
            ),
        ] {
            let full = folder::on_disk(&root, path);
            fs::create_dir_all(full.parent().expect("parent")).expect("dirs");
            fs::write(full, text).expect("write");
        }
        root
    }

    fn options(home: &Path, out: &Path) -> Options {
        Options {
            out: Some(out.to_path_buf()),
            home: Some(home.to_path_buf()),
            ..Options::default()
        }
    }

    fn codes(report: &Report) -> Vec<&str> {
        report
            .failure
            .iter()
            .map(|failure| &failure.finding)
            .chain(&report.findings)
            .map(|finding| finding.code)
            .collect()
    }

    #[test]
    fn a_plugin_folder_is_zipped() {
        let home = tempfile::tempdir().expect("home");
        let out = tempfile::tempdir().expect("out");
        let report = crate::source(&plugin(home.path()), &options(home.path(), out.path()));
        assert_eq!(report.outcome(), Outcome::Ok, "{:?}", codes(&report));
        assert!(out.path().join("weather-helper-1.0.0-source.zip").is_file());
    }

    #[test]
    fn folders_that_are_no_plugins_are_refused() {
        let home = tempfile::tempdir().expect("home");
        let root = plugin(home.path());
        let above = home.path().parent().expect("parent");
        assert_eq!(unsendable(home.path(), Some(home.path())), Some("home"));
        assert_eq!(unsendable(above, Some(home.path())), Some("home"));
        assert_eq!(unsendable(Path::new("/"), Some(home.path())), Some("root"));
        #[cfg(unix)]
        assert_eq!(
            unsendable(Path::new("/usr/bin"), Some(home.path())),
            Some("system")
        );
        assert_eq!(unsendable(&root, Some(home.path())), None);
        let out = tempfile::tempdir().expect("out");
        let report = crate::source(home.path(), &options(home.path(), out.path()));
        assert_eq!(codes(&report), ["unsendable_folder"]);
        assert_eq!(report.outcome(), Outcome::Problems);
    }

    #[test]
    fn nothing_is_sent_while_a_secret_is_in_the_folder() {
        let home = tempfile::tempdir().expect("home");
        let out = tempfile::tempdir().expect("out");
        let root = plugin(home.path());
        fs::write(root.join(".env"), "TOKEN=1").expect("env");
        fs::create_dir_all(root.join("certs")).expect("certs");
        fs::write(root.join("certs/server.pem"), "-----").expect("pem");
        let report = crate::source(&root, &options(home.path(), out.path()));
        assert_eq!(codes(&report), ["secret_file", "secret_file"]);
        let files: Vec<_> = report.findings.iter().map(|f| f.file.clone()).collect();
        assert_eq!(
            files,
            [Some(".env".to_owned()), Some("certs/server.pem".to_owned())]
        );
        assert!(fs::read_dir(out.path()).expect("out").next().is_none());
    }

    #[test]
    fn a_toolchain_file_stops_every_command() {
        let home = tempfile::tempdir().expect("home");
        let out = tempfile::tempdir().expect("out");
        let root = plugin(home.path());
        let options = options(home.path(), out.path());
        let passed = crate::check(&root, &options);
        assert_eq!(passed.outcome(), Outcome::Ok, "{:?}", codes(&passed));
        for name in ["rust-toolchain.toml", "rust-toolchain"] {
            let file = root.join(name);
            fs::write(&file, "[toolchain]\nchannel = \"1.100.1\"\n").expect("write");
            for report in [
                crate::check(&root, &options),
                crate::fetch(&root, &out.path().join("deps"), &options),
                crate::build(&root, &options),
                crate::pack(&root, &options),
                crate::source(&root, &options),
            ] {
                let command = report.command;
                assert_eq!(codes(&report), ["rust_toolchain_file"], "{command} {name}");
                assert_eq!(report.outcome(), Outcome::Problems, "{command} {name}");
            }
            fs::remove_file(&file).expect("remove");
        }
        assert!(fs::read_dir(out.path()).expect("out").next().is_none());
    }

    #[test]
    fn a_zip_over_the_limit_is_refused() {
        let home = tempfile::tempdir().expect("home");
        let out = tempfile::tempdir().expect("out");
        let root = plugin(home.path());
        let options = Options {
            max_source_bytes: Some(64),
            ..options(home.path(), out.path())
        };
        let report = crate::source(&root, &options);
        assert_eq!(codes(&report), ["too_large"]);
        let limit = report.findings[0]
            .args
            .iter()
            .find(|(name, _)| *name == "max_bytes")
            .map(|(_, value)| value.as_str());
        assert_eq!(limit, Some("64"));
    }
}
