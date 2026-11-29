use std::collections::BTreeMap;
use std::fs::{self, Metadata};
use std::io::{self, Read};
use std::os::windows::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

use cm_runtime_service::manifest::{BROWSER_MANIFEST, Role};
use cm_runtime_service::windows::InstalledRelease;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::browser::core_check::{self, Problem};

const MANIFEST: &str = "cm-browser-manifest.json";
const MAIN: &str = "chrome.exe";
const MAX_FILES: usize = 10000;
const MAX_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u8,
    platform: String,
    fingerprint_algorithm: u32,
    spawn_broker: u8,
    network_ipc: u8,
    #[serde(default)]
    devtools_ipc: u8,
    #[serde(default)]
    local_services_gate: u8,
    #[serde(default)]
    profile_crypto: u8,
    #[serde(default)]
    profile_rekey: u8,
    #[serde(default)]
    lan_access: u8,
    gate_build: bool,
    chromium_version: String,
    source_revision: String,
    files: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    identity: (u64, u64),
    size: u64,
    attributes: u32,
    created: u64,
    modified: u64,
}

pub(super) struct Bundle {
    pub(super) fingerprint_algorithm: u32,
    pub(super) local_services: super::super::local_services::CoreGate,
    pub(super) devtools: bool,
    /// The core shows our LAN notice and knows the broker's LAN error names.
    pub(super) lan_access: bool,
    pub(super) profile_crypto: bool,
    pub(super) profile_rekey: bool,
    pub(super) main: PathBuf,
    root: PathBuf,
    stamps: BTreeMap<PathBuf, Stamp>,
}

impl Bundle {
    /// The core installed beside this program, its file list named by the signed inventory.
    pub(super) fn installed() -> io::Result<Self> {
        let release = InstalledRelease::control_current()?;
        let signed = release
            .manifest
            .files
            .iter()
            .find(|member| {
                member.role == Role::Browser && member.path == Path::new(BROWSER_MANIFEST)
            })
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        let executable = cm_platform::without_verbatim_prefix(&std::env::current_exe()?);
        let folder = executable
            .parent()
            .ok_or_else(|| io::Error::from(Problem::FileList))?;
        Self::load(&folder.join("browser"), Some(&signed.sha256))
    }

    /// Checks that `root` holds exactly the manifest's files with their sizes and hashes, and
    /// that the manifest itself is the one `signed_manifest` names, when given. Names compare
    /// without case, as Windows opens them. A failure names the rule and the path inside `root`.
    pub(super) fn load(root: &Path, signed_manifest: Option<&str>) -> io::Result<Self> {
        let manifest_path = root.join(MANIFEST);
        let manifest_stamp = stamp(root, &manifest_path)?;
        stamp(root, &root.join(MAIN))?;
        let bytes = read(root, &manifest_path, 4 * 1024 * 1024)?;
        if signed_manifest.is_some_and(|expected| !hex(&Sha256::digest(&bytes)).eq(expected)) {
            return Err(Problem::Inventory.into());
        }
        let manifest: Manifest =
            serde_json::from_slice(&bytes).map_err(|_| io::Error::from(Problem::FileList))?;
        if manifest.version != 1
            || manifest.platform != "windows-x64"
            || !cm_store::is_supported_browser_fingerprint_version(manifest.fingerprint_algorithm)
            || manifest.spawn_broker != 0
            || manifest.network_ipc != 1
            || manifest.devtools_ipc > 1
            || manifest.local_services_gate > 1
            || manifest.lan_access > 1
            || manifest.profile_crypto > 1
            || manifest.profile_rekey > manifest.profile_crypto
            || manifest.gate_build
            || manifest.chromium_version.len() > 64
            || manifest.source_revision.len() != 40
            || !manifest
                .source_revision
                .bytes()
                .all(|value| value.is_ascii_hexdigit())
            || manifest.files.is_empty()
            || manifest.files.len() > MAX_FILES
        {
            return Err(Problem::FileList.into());
        }
        let mut expected = BTreeMap::new();
        for entry in &manifest.files {
            let name = relative(&entry.path)?;
            if entry.sha256.len() != 64
                || entry.size > MAX_FILE_BYTES
                || expected.insert(key(&name), (name, entry)).is_some()
            {
                return Err(Problem::FileList.into());
            }
        }
        if !expected.contains_key(MAIN) {
            return Err(Problem::FileList.into());
        }
        let mut found = Found::default();
        scan(root, root, &mut found, 0)?;
        found.files.remove(&key(Path::new(MANIFEST)));
        let mut extra = found.duplicates;
        extra.extend(
            found
                .files
                .iter()
                .filter(|(name, _)| !expected.contains_key(*name))
                .map(|(_, spelled)| spelled.clone()),
        );
        extra.sort();
        if let Some(problem) = Problem::extra(&extra) {
            return Err(problem.into());
        }
        let missing: Vec<String> = expected
            .iter()
            .filter(|(name, _)| !found.files.contains_key(*name))
            .map(|(_, (name, _))| core_check::name(Path::new(""), name))
            .collect();
        if let Some(problem) = Problem::missing(&missing) {
            return Err(problem.into());
        }
        let mut stamps = BTreeMap::new();
        stamps.insert(manifest_path.clone(), manifest_stamp);
        for (name, entry) in expected.values() {
            let path = root.join(name);
            let before = stamp(root, &path)?;
            if before.size != entry.size || hash(root, &path)? != entry.sha256 {
                return Err(Problem::Mismatch(core_check::name(root, &path)).into());
            }
            if stamp(root, &path)? != before {
                return Err(Problem::Changed(core_check::name(root, &path)).into());
            }
            stamps.insert(path, before);
        }
        let bundle = Self {
            fingerprint_algorithm: manifest.fingerprint_algorithm,
            local_services: super::super::local_services::CoreGate::from_manifest_version(
                manifest.local_services_gate,
            ),
            devtools: manifest.devtools_ipc == 1,
            lan_access: manifest.lan_access == 1,
            profile_crypto: manifest.profile_crypto == 1,
            profile_rekey: manifest.profile_rekey == 1,
            main: root.join(MAIN),
            root: root.to_path_buf(),
            stamps,
        };
        bundle.unchanged()?;
        Ok(bundle)
    }

    pub(super) fn unchanged(&self) -> io::Result<()> {
        for (path, expected) in &self.stamps {
            if stamp(&self.root, path)? != *expected {
                return Err(Problem::Changed(core_check::name(&self.root, path)).into());
            }
        }
        Ok(())
    }
}

/// A manifest name as one plain spelling inside the core: no aliases, streams or escapes.
fn relative(value: &str) -> io::Result<PathBuf> {
    let path = Path::new(value);
    if value.is_empty()
        || value.len() > 1024
        || value.contains(['\\', ':'])
        || value.ends_with(['.', ' '])
        || !path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(Problem::FileList.into());
    }
    Ok(path.components().collect())
}

/// How Windows compares a name inside the core: without case.
fn key(path: &Path) -> String {
    core_check::name(Path::new(""), path).to_ascii_lowercase()
}

/// The files under the core by [`key`], each with its spelling on disk, and the spellings of
/// any that differ only in case from one already found.
#[derive(Default)]
struct Found {
    files: BTreeMap<String, String>,
    duplicates: Vec<String>,
}

fn is_link(metadata: &Metadata) -> bool {
    metadata.file_type().is_symlink() || cm_platform::is_reparse(metadata)
}

fn stamp(root: &Path, path: &Path) -> io::Result<Stamp> {
    let metadata = fs::symlink_metadata(path).map_err(|error| core_check::at(root, path, error))?;
    if is_link(&metadata) {
        return Err(Problem::Link(core_check::name(root, path)).into());
    }
    if !metadata.is_file() {
        return Err(Problem::Unsupported(core_check::name(root, path)).into());
    }
    let file =
        cm_platform::open_without_links(path).map_err(|error| core_check::at(root, path, error))?;
    if cm_platform::file_link_count(&file).map_err(|error| core_check::at(root, path, error))? != 1
    {
        return Err(Problem::Link(core_check::name(root, path)).into());
    }
    Ok(Stamp {
        identity: cm_platform::file_identity(&file)
            .map_err(|error| core_check::at(root, path, error))?,
        size: metadata.file_size(),
        attributes: metadata.file_attributes(),
        created: metadata.creation_time(),
        modified: metadata.last_write_time(),
    })
}

fn read(root: &Path, path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    cm_platform::open_without_links(path)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|error| core_check::at(root, path, error))?;
    if bytes.len() as u64 > limit {
        return Err(Problem::FileList.into());
    }
    Ok(bytes)
}

fn hash(root: &Path, path: &Path) -> io::Result<String> {
    let mut digest = Sha256::new();
    let mut input =
        cm_platform::open_without_links(path).map_err(|error| core_check::at(root, path, error))?;
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let size = input
            .read(&mut buffer)
            .map_err(|error| core_check::at(root, path, error))?;
        if size == 0 {
            break;
        }
        digest.update(&buffer[..size]);
    }
    Ok(hex(&digest.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn scan(root: &Path, directory: &Path, found: &mut Found, depth: usize) -> io::Result<()> {
    if depth > 32 || found.files.len() > MAX_FILES {
        return Err(Problem::Unsupported(core_check::name(root, directory)).into());
    }
    let entries =
        fs::read_dir(directory).map_err(|error| core_check::at(root, directory, error))?;
    for entry in entries {
        let path = entry
            .map_err(|error| core_check::at(root, directory, error))?
            .path();
        let metadata =
            fs::symlink_metadata(&path).map_err(|error| core_check::at(root, &path, error))?;
        if is_link(&metadata) {
            return Err(Problem::Link(core_check::name(root, &path)).into());
        }
        if metadata.is_dir() {
            scan(root, &path, found, depth + 1)?;
        } else if metadata.is_file() {
            let spelled = core_check::name(root, &path);
            if found
                .files
                .insert(spelled.to_ascii_lowercase(), spelled.clone())
                .is_some()
            {
                found.duplicates.push(spelled);
            }
        } else {
            return Err(Problem::Unsupported(core_check::name(root, &path)).into());
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(super) mod tests {
    use super::*;

    /// A valid core with capabilities a test can start; its files are not a browser.
    pub(in super::super) fn write_valid_core(root: &Path) -> Bundle {
        write_core(root, CORE, false);
        Bundle::load(root, None).unwrap()
    }

    fn write_core(root: &Path, files: &[(&str, &[u8])], gate_build: bool) {
        let entries: Vec<_> = files
            .iter()
            .map(|(name, bytes)| {
                let path = root.join(name);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(&path, bytes).unwrap();
                let digest = hex(&Sha256::digest(bytes));
                serde_json::json!({"path": name, "size": bytes.len(), "sha256": digest})
            })
            .collect();
        let manifest = serde_json::json!({
            "version": 1, "platform": "windows-x64", "fingerprint_algorithm": 1, "spawn_broker": 0,
            "network_ipc": 1, "gate_build": gate_build, "chromium_version": "156.0.8078.48",
            "source_revision": "d0c02bfad08ec92a6ffcf989e53cd995e6381a4c", "files": entries,
        });
        fs::write(root.join(MANIFEST), manifest.to_string()).unwrap();
    }

    const CORE: &[(&str, &[u8])] = &[("chrome.exe", b"main"), ("locales/en-US.pak", b"text")];

    #[test]
    fn accepts_exactly_the_manifest_files() {
        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        let bundle = Bundle::load(directory.path(), None).unwrap();
        assert_eq!(bundle.main, directory.path().join("chrome.exe"));
    }

    #[test]
    fn accepts_known_fingerprint_capabilities_and_rejects_unknown_versions() {
        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        let path = directory.path().join(MANIFEST);
        let mut manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        for version in [1, 2, 0, 3] {
            manifest["fingerprint_algorithm"] = version.into();
            fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
            let bundle = Bundle::load(directory.path(), None);
            if matches!(version, 1 | 2) {
                assert_eq!(bundle.unwrap().fingerprint_algorithm, version);
            } else {
                assert!(bundle.is_err());
            }
        }
    }

    #[test]
    fn checks_the_manifest_against_the_signed_inventory() {
        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        let signed = hex(&Sha256::digest(
            fs::read(directory.path().join(MANIFEST)).unwrap(),
        ));
        assert!(Bundle::load(directory.path(), Some(&signed)).is_ok());
        assert!(Bundle::load(directory.path(), Some(&"0".repeat(64))).is_err());
    }

    #[test]
    fn a_missing_core_reads_as_missing() {
        let directory = tempfile::tempdir().unwrap();
        let error = Bundle::load(&directory.path().join("browser"), None)
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn refuses_diagnostic_extra_changed_or_missing_files() {
        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, true);
        assert!(
            Bundle::load(directory.path(), None).is_err(),
            "diagnostic core"
        );

        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        fs::write(directory.path().join("injected.dll"), b"x").unwrap();
        assert!(Bundle::load(directory.path(), None).is_err(), "extra file");

        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        fs::write(directory.path().join("locales/en-US.pak"), b"TEXT").unwrap();
        assert!(
            Bundle::load(directory.path(), None).is_err(),
            "changed bytes"
        );

        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        fs::remove_file(directory.path().join("locales/en-US.pak")).unwrap();
        assert!(
            Bundle::load(directory.path(), None).is_err(),
            "missing file"
        );
    }

    fn problem_of(result: io::Result<Bundle>) -> Problem {
        core_check::problem(&result.err().unwrap()).unwrap().clone()
    }

    #[test]
    fn a_failure_names_its_rule_and_the_file_inside_the_core() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        write_core(root, CORE, false);
        fs::write(root.join("debug.log"), b"x").unwrap();
        fs::create_dir(root.join("old")).unwrap();
        fs::write(root.join("old").join("chrome.dll"), b"x").unwrap();
        let error = Bundle::load(root, None).err().unwrap();
        assert_eq!(
            error.to_string(),
            "invalid browser assets: extra file: debug.log and 1 more"
        );
        assert!(!error.to_string().contains(&*root.to_string_lossy()));
        fs::remove_file(root.join("debug.log")).unwrap();
        assert_eq!(
            problem_of(Bundle::load(root, None)),
            Problem::Extra {
                path: "old/chrome.dll".into(),
                more: 0
            }
        );
        fs::remove_dir_all(root.join("old")).unwrap();

        fs::write(root.join("locales").join("en-US.pak"), b"TEXT").unwrap();
        assert_eq!(
            problem_of(Bundle::load(root, None)),
            Problem::Mismatch("locales/en-US.pak".into())
        );
        fs::remove_file(root.join("locales").join("en-US.pak")).unwrap();
        let error = Bundle::load(root, None).err().unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert_eq!(
            core_check::problem(&error),
            Some(&Problem::Missing {
                path: "locales/en-US.pak".into(),
                more: 0
            })
        );

        write_core(root, CORE, false);
        assert_eq!(
            problem_of(Bundle::load(root, Some(&"0".repeat(64)))),
            Problem::Inventory
        );
    }

    #[test]
    fn names_that_differ_only_in_case_are_the_same_file() {
        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        fs::rename(
            directory.path().join("locales"),
            directory.path().join("Locales"),
        )
        .unwrap();
        fs::rename(
            directory.path().join("chrome.exe"),
            directory.path().join("Chrome.EXE"),
        )
        .unwrap();
        assert!(Bundle::load(directory.path(), None).is_ok());
    }

    #[test]
    fn notices_a_file_replaced_after_the_check() {
        let directory = tempfile::tempdir().unwrap();
        write_core(directory.path(), CORE, false);
        let bundle = Bundle::load(directory.path(), None).unwrap();
        bundle.unchanged().unwrap();
        let path = directory.path().join("chrome.exe");
        fs::remove_file(&path).unwrap();
        fs::write(&path, b"main").unwrap();
        assert!(bundle.unchanged().is_err());
    }

    #[test]
    fn asset_names_cannot_escape_or_alias_the_inventory() {
        for name in [
            "",
            r"C:\core",
            "/core",
            "../core",
            "core/../../tmp",
            "./core",
            r"core\file",
            "core.dll:stream",
            "core.",
            "core ",
        ] {
            assert!(relative(name).is_err(), "{name}");
        }
        assert_eq!(
            relative("locales/en-US.pak").unwrap(),
            Path::new("locales").join("en-US.pak")
        );
    }
}
