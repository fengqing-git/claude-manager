use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use cm_platform::code_signature::SigningIdentity;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::Digest;

use super::super::{Result, failed, whole_hash};
pub(super) use super::profile_hash::tree_hash;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Asset {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Seed {
    pub root: PathBuf,
    pub project_root: PathBuf,
    pub nonce: String,
    pub source_encryption_version: u32,
    pub test_program: Asset,
    pub helper: Asset,
    pub core_manifest: Asset,
    pub mcp_manifest: Asset,
    pub base_components: PathBuf,
    pub offline_packages: PathBuf,
}

pub(super) fn ensure(condition: bool, code: &str) -> Result<()> {
    condition.then_some(()).ok_or_else(|| failed(code))
}

fn canonical(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|_| failed("asset_path_invalid"))
}

fn validate_roots(data: &Path, projects: &Path) -> Result<()> {
    ensure(
        !data.starts_with(projects) && !projects.starts_with(data),
        "fixture_roots_overlap",
    )?;
    for root in [data, projects] {
        ensure(
            root.is_absolute()
                && matches!(fs::symlink_metadata(root), Err(error) if error.kind() == std::io::ErrorKind::NotFound),
            "browser_archive_root_must_be_new",
        )?;
        let parent = root
            .parent()
            .ok_or_else(|| failed("browser_archive_parent_missing"))?;
        let metadata =
            fs::metadata(parent).map_err(|_| failed("browser_archive_parent_metadata"))?;
        ensure(
            canonical(parent)? == parent
                && metadata.is_dir()
                && metadata.uid() == nix::unistd::geteuid().as_raw(),
            "browser_archive_parent_not_owned",
        )?;
    }
    Ok(())
}

pub(super) fn owned_file(path: &Path) -> Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)
        .map_err(|_| failed("owned_file_unavailable"))?;
    let metadata = file.metadata().map_err(|_| failed("owned_file_metadata"))?;
    ensure(
        metadata.is_file()
            && metadata.nlink() == 1
            && metadata.uid() == nix::unistd::geteuid().as_raw()
            && metadata.mode() & 0o022 == 0,
        "unowned_file",
    )?;
    Ok(file)
}

impl Asset {
    fn verify(&self) -> Result<()> {
        let file = owned_file(&self.path)?;
        ensure(
            file.metadata().map_err(|_| failed("asset_metadata"))?.len() == self.bytes
                && self.sha256.len() == 64
                && whole_hash(&self.path)? == self.sha256,
            "asset_hash_mismatch",
        )
    }
}

impl Seed {
    pub fn read() -> Result<Self> {
        let path = std::env::var_os("CM_ACCOUNT_ARCHIVE_BROWSER_CONFIG")
            .map(PathBuf::from)
            .ok_or_else(|| failed("browser_archive_seed_required"))?;
        let mut file = owned_file(&path)?;
        ensure(
            file.metadata().map_err(|_| failed("seed_metadata"))?.mode() & 0o077 == 0,
            "seed_permissions_not_private",
        )?;
        ensure(
            file.metadata().map_err(|_| failed("seed_metadata"))?.len() <= 65536,
            "seed_too_large",
        )?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)
            .map_err(|_| failed("seed_read_failed"))?;
        let seed: Self =
            serde_json::from_slice(&bytes).map_err(|_| failed("invalid_browser_archive_seed"))?;
        ensure(
            seed.nonce.len() == 32
                && seed
                    .nonce
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
                && seed.source_encryption_version <= 1,
            "invalid_browser_archive_mode",
        )?;
        validate_roots(&seed.root, &seed.project_root)?;
        for asset in [
            &seed.test_program,
            &seed.helper,
            &seed.core_manifest,
            &seed.mcp_manifest,
        ] {
            asset.verify()?;
        }
        ensure(
            canonical(
                &std::env::current_exe().map_err(|_| failed("current_program_unavailable"))?,
            )? == canonical(&seed.test_program.path)?,
            "unreviewed_test_program",
        )?;
        let programs = seed
            .test_program
            .path
            .parent()
            .ok_or_else(|| failed("missing_programs_directory"))?;
        let contents = programs
            .parent()
            .ok_or_else(|| failed("missing_contents_directory"))?;
        let app = contents
            .parent()
            .ok_or_else(|| failed("missing_private_app"))?;
        ensure(
            programs.file_name().is_some_and(|name| name == "MacOS")
                && contents.file_name().is_some_and(|name| name == "Contents")
                && app.extension().is_some_and(|name| name == "app")
                && canonical(app)? == app
                && !app.starts_with("/Applications")
                && !app.starts_with("/System"),
            "requires_private_signed_app",
        )?;
        let resources = contents.join("Resources");
        ensure(
            canonical(&programs.join("cm-vmhelper"))? == canonical(&seed.helper.path)?
                && canonical(
                    &resources
                        .join("browser/Chromium.app/Contents/Resources/cm-browser-manifest.json"),
                )? == canonical(&seed.core_manifest.path)?
                && canonical(&resources.join("mcp/chrome-devtools/manifest.json"))?
                    == canonical(&seed.mcp_manifest.path)?
                && canonical(&resources.join("linux-packages"))?
                    == canonical(&seed.offline_packages)?,
            "asset_lookup_mismatch",
        )?;
        let signer = SigningIdentity::current().map_err(|_| failed("test_program_unsigned"))?;
        for path in [
            app.to_owned(),
            seed.helper.path.clone(),
            programs.join("cm-browser-launcher"),
            resources.join("browser/Chromium.app"),
            resources.join("mcp/chrome-devtools/node"),
        ] {
            signer
                .verify(&path)
                .map_err(|_| failed("private_asset_signature_mismatch"))?;
        }
        let core: Value = serde_json::from_reader(owned_file(&seed.core_manifest.path)?)
            .map_err(|_| failed("core_manifest_invalid"))?;
        ensure(
            core["gate_build"] == false
                && core["profile_crypto"] == 1
                && core["profile_rekey"] == 1
                && core["devtools_ipc"] == 1
                && core["local_services_gate"] == 1,
            "core_lacks_portable_profile_capability",
        )?;
        cm_instance::OfflinePackages::in_directory(&seed.offline_packages)
            .map_err(|_| failed("offline_package_manifest_invalid"))?;
        Ok(seed)
    }

    pub fn create_root(&self) -> Result<()> {
        validate_roots(&self.root, &self.project_root)?;
        for root in [&self.root, &self.project_root] {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(root)
                .map_err(|_| failed("private_root_create_failed"))?;
        }
        self.save("owner.json", &json!({"nonce":self.nonce,"purpose":"account-browser-copy","sourceEncryptionVersion":self.source_encryption_version}))
    }

    pub fn project(&self, target: bool) -> PathBuf {
        self.project_root.join(if target {
            "target-project"
        } else {
            "source-project"
        })
    }

    pub fn save(&self, name: &str, value: &Value) -> Result<()> {
        ensure(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte)),
            "invalid_artifact_name",
        )?;
        fs::write(
            self.root.join(name),
            serde_json::to_vec_pretty(value).map_err(|_| failed("receipt_serialization_failed"))?,
        )
        .map_err(|_| failed("receipt_write_failed"))
    }
}

pub(super) fn verify_base(path: &Path) -> Result<()> {
    const EXPECTED: &str = "51dcc0ecddc2c6625f69cd6ede21e77addcf884b4a688fde01423b77e6fd4bb9c5319d6f98d238449acac8c2287ecfb1a22c1df2d5a2f509c69cbb09b39a47d1";
    let mut file = owned_file(path)?;
    let mut hash = sha2::Sha512::new();
    let mut buffer = vec![0_u8; 1024 * 1024];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|_| failed("base_hash_read_failed"))?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    let actual: String = hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    ensure(actual == EXPECTED, "base_image_not_official_fixture")
}

#[test]
fn fixture_inputs_reject_links_and_writable_files_before_reading_them() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("input");
    fs::write(&file, b"owned metadata").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(owned_file(&file).is_ok());
    let link = root.path().join("link");
    symlink(&file, &link).unwrap();
    assert!(owned_file(&link).is_err());
    let hardlink = root.path().join("hardlink");
    fs::hard_link(&file, &hardlink).unwrap();
    assert!(owned_file(&hardlink).is_err());
    fs::remove_file(hardlink).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o666)).unwrap();
    assert!(owned_file(&file).is_err());
    assert_eq!(fs::read(file).unwrap(), b"owned metadata");
}

#[test]
fn fixture_roots_require_new_separate_paths_and_canonical_owned_parents() {
    use std::os::unix::fs::symlink;

    let owned = tempfile::tempdir().unwrap();
    let parent = owned.path().canonicalize().unwrap();
    let data = parent.join("data");
    let projects = parent.join("projects");
    assert!(validate_roots(&data, &projects).is_ok());
    assert!(validate_roots(&data, &data).is_err());
    assert!(validate_roots(&data, &data.join("projects")).is_err());
    assert!(validate_roots(&projects.join("data"), &projects).is_err());
    assert!(validate_roots(Path::new("relative"), &projects).is_err());
    let alias = parent.join("alias");
    symlink(&parent, &alias).unwrap();
    assert!(validate_roots(&alias.join("data"), &projects).is_err());
    symlink(parent.join("absent"), &data).unwrap();
    assert!(validate_roots(&data, &projects).is_err());
    fs::remove_file(&data).unwrap();
    fs::create_dir(&projects).unwrap();
    assert!(validate_roots(&data, &projects).is_err());
}
