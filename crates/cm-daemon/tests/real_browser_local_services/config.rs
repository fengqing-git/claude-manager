use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use cm_model::Profile;
use cm_platform::Paths;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Asset {
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Seed {
    pub root: PathBuf,
    pub nonce: String,
    pub base_components: PathBuf,
    pub test_program: Asset,
    pub helper: Asset,
    pub core_manifest: Asset,
    pub mcp_manifest: Asset,
    pub offline_packages: PathBuf,
    pub hmr_archive: Asset,
}

pub fn canonical(path: &Path) -> Result<PathBuf> {
    path.canonicalize()
        .map_err(|error| format!("canonical fixture path: {error}"))
}

pub fn ensure(value: bool, message: &str) -> Result<()> {
    value.then_some(()).ok_or_else(|| message.to_owned())
}

pub fn private(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|error| format!("new private fixture directory: {error}"))
}

pub fn save(path: &Path, value: &Value) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    fs::write(path, bytes).map_err(|error| format!("private receipt: {error}"))
}

pub fn action(root: &Path, name: &str, code: &str) -> Result<()> {
    ensure(
        !name.is_empty()
            && name.len() <= 128
            && !code.is_empty()
            && code.len() <= 64
            && name
                .bytes()
                .chain(code.bytes())
                .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte)),
        "invalid safe fixture action or code",
    )?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(root.join("actions.jsonl"))
        .map_err(|error| format!("fixture action receipt: {error}"))?;
    let mut line = serde_json::to_vec(&json!({"action":name,"code":code}))
        .map_err(|error| error.to_string())?;
    line.push(b'\n');
    file.write_all(&line)
        .map_err(|error| format!("fixture action receipt: {error}"))?;
    println!("local_fixture_action={name} code={code}");
    Ok(())
}

pub fn api<T>(
    root: &Path,
    name: &str,
    result: std::result::Result<T, cm_proto::ApiError>,
) -> Result<T> {
    let code = result
        .as_ref()
        .err()
        .map(|error| error.code.to_string())
        .unwrap_or_else(|| "ok".into());
    action(root, name, &code)?;
    result.map_err(|_| format!("{name}: {code}"))
}

pub fn digest(path: &Path) -> Result<String> {
    let mut source = fs::File::open(path).map_err(|error| format!("fixture asset: {error}"))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let read = source
            .read(&mut buffer)
            .map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        hash.update(&buffer[..read]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

impl Asset {
    pub fn verify(&self) -> Result<()> {
        let metadata = fs::symlink_metadata(&self.path).map_err(|error| error.to_string())?;
        ensure(
            self.path.is_absolute()
                && metadata.is_file()
                && self.bytes == metadata.len()
                && self.bytes <= 512 * 1024 * 1024
                && self.sha256.len() == 64
                && self.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()),
            "invalid pinned fixture asset",
        )?;
        ensure(
            digest(&self.path)? == self.sha256,
            "fixture asset checksum mismatch",
        )
    }
}

impl Seed {
    pub fn read() -> Result<Self> {
        let file = std::env::var_os("CM_LOCAL_BROWSER_CONFIG")
            .ok_or("explicit private fixture seed is required")?;
        let metadata = fs::symlink_metadata(&file).map_err(|error| error.to_string())?;
        ensure(
            metadata.is_file() && metadata.len() <= 16 * 1024,
            "invalid fixture seed",
        )?;
        let seed: Self =
            serde_json::from_slice(&fs::read(file).map_err(|error| error.to_string())?)
                .map_err(|error| format!("fixture seed: {error}"))?;
        seed.validate()?;
        Ok(seed)
    }

    fn validate(&self) -> Result<()> {
        ensure(
            self.core_manifest.bytes <= 4 * 1024 * 1024
                && self.mcp_manifest.bytes <= 4 * 1024 * 1024
                && self.hmr_archive.bytes <= 256 * 1024 * 1024,
            "fixture manifest or compressed HMR archive exceeds its bound",
        )?;
        ensure(
            self.nonce.len() == 32
                && self
                    .nonce
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "invalid fixture nonce",
        )?;
        ensure(
            self.root.is_absolute()
                && self.root.file_name().and_then(|name| name.to_str())
                    == Some(&format!("cm-local-{}.noindex", self.nonce))
                && !self.root.try_exists().map_err(|error| error.to_string())?,
            "fixture root must be new and nonce named",
        )?;
        let parent = canonical(self.root.parent().ok_or("no fixture parent")?)?;
        let metadata = fs::symlink_metadata(&parent).map_err(|error| error.to_string())?;
        ensure(
            metadata.is_dir()
                && metadata.uid() == nix::unistd::Uid::current().as_raw()
                && metadata.mode() & 0o077 == 0,
            "fixture parent must be private and owned",
        )?;
        Paths::with_root(Profile::Dev, self.root.join("data"))
            .check_socket_path()
            .map_err(|error| error.to_string())?;
        let available = nix::sys::statvfs::statvfs(&parent).map_err(|error| error.to_string())?;
        ensure(
            u64::from(available.blocks_available()).saturating_mul(available.fragment_size())
                >= 104_u64 << 30,
            "two retained fixture disks require 104 GiB free to retain 64 GiB headroom",
        )
    }
}

#[test]
fn a_seed_refuses_existing_or_unowned_fixture_roots_before_starting_any_process() {
    let temp = tempfile::tempdir().unwrap();
    let asset = Asset {
        path: temp.path().join("unused"),
        bytes: 0,
        sha256: "0".repeat(64),
    };
    let seed = Seed {
        root: temp.path().to_owned(),
        nonce: "a".repeat(32),
        base_components: temp.path().into(),
        test_program: asset.clone(),
        helper: asset.clone(),
        core_manifest: asset.clone(),
        mcp_manifest: asset.clone(),
        offline_packages: temp.path().into(),
        hmr_archive: asset,
    };
    assert!(seed.validate().is_err());
}

#[test]
fn asset_checksums_use_the_exact_lowercase_sha256_representation() {
    let file = tempfile::NamedTempFile::new().unwrap();
    fs::write(file.path(), b"abc").unwrap();
    assert_eq!(
        digest(file.path()).unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn action_receipts_never_include_rpc_parameters_or_error_messages() {
    let root = tempfile::tempdir().unwrap();
    let failed = api::<()>(
        root.path(),
        "browser.close.a",
        Err(cm_proto::ApiError::invalid_request(
            "fixture-private-message",
        )),
    );
    assert_eq!(failed.unwrap_err(), "browser.close.a: invalid_request");
    let contents = fs::read_to_string(root.path().join("actions.jsonl")).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&contents).unwrap(),
        json!({"action":"browser.close.a","code":"invalid_request"})
    );
    assert!(!contents.contains("fixture-private-message"));
    assert!(action(root.path(), "unsafe/action", "ok").is_err());
}
