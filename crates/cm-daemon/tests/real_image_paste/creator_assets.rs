use std::fs;
use std::io::Read;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use cm_model::Profile;
use cm_platform::Paths;
use cm_vm::image::{ImageCache, ImageSource};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256, Sha512};

use super::super::support::{ARM_SHA, Config, Result, canonical, save};

const RAW_SHA512: &str = "51dcc0ecddc2c6625f69cd6ede21e77addcf884b4a688fde01423b77e6fd4bb9c5319d6f98d238449acac8c2287ecfb1a22c1df2d5a2f509c69cbb09b39a47d1";

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Seed {
    pub fixture_root: PathBuf,
    pub nonce: String,
    pub base_components: PathBuf,
    pub helper: PathBuf,
    pub helper_sha256: String,
    pub public_cli: PathBuf,
    pub offline_packages: PathBuf,
    #[serde(default)]
    pub host_cli: Option<PathBuf>,
    #[serde(default)]
    pub host_cli_sha256: Option<String>,
}

pub fn private(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|_| "a fixture directory must be new".into())
}

pub fn hash_file(path: &Path, sha512: bool) -> Result<String> {
    let mut source = fs::File::open(path).map_err(|_| "public asset cannot be opened")?;
    let mut hash256 = Sha256::new();
    let mut hash512 = Sha512::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let count = source
            .read(&mut buffer)
            .map_err(|_| "public asset cannot be read")?;
        if count == 0 {
            break;
        }
        if sha512 {
            hash512.update(&buffer[..count]);
        } else {
            hash256.update(&buffer[..count]);
        }
    }
    let bytes = if sha512 {
        hash512.finalize().to_vec()
    } else {
        hash256.finalize().to_vec()
    };
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn read_seed() -> Result<Seed> {
    let file =
        std::env::var_os("CM_IMAGE_PASTE_CREATOR_CONFIG").ok_or("creator seed is required")?;
    let metadata = fs::symlink_metadata(&file).map_err(|_| "creator seed is missing")?;
    if !metadata.is_file() || metadata.len() > 16 * 1024 {
        return Err("invalid creator seed".into());
    }
    let seed: Seed =
        serde_json::from_slice(&fs::read(file).map_err(|_| "creator seed cannot be read")?)
            .map_err(|_| "invalid creator seed")?;
    if !seed.fixture_root.is_absolute()
        || seed.nonce.len() != 32
        || !seed
            .nonce
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        || seed.fixture_root.file_name().and_then(|name| name.to_str())
            != Some(&format!("cm-real-image-{}.noindex", seed.nonce))
        || seed
            .fixture_root
            .try_exists()
            .map_err(|_| "cannot check new fixture root")?
    {
        return Err("creator requires a new nonce-named fixture root".into());
    }
    Paths::with_root(Profile::Dev, seed.fixture_root.join("data"))
        .check_socket_path()
        .map_err(|_| "fixture socket path exceeds the Unix limit")?;
    if !seed.fixture_root.starts_with("/Users") && !seed.fixture_root.starts_with("/Volumes") {
        return Err("fixture project must be under a permitted macOS project root".into());
    }
    let parent = canonical(seed.fixture_root.parent().ok_or("invalid fixture root")?)?;
    let available = nix::sys::statvfs::statvfs(&parent).map_err(|_| "cannot read free space")?;
    if u64::from(available.blocks_available()).saturating_mul(available.fragment_size())
        < (84_u64 << 30)
    {
        return Err("fixture requires at least 84 GiB free to retain 64 GiB headroom".into());
    }
    Ok(seed)
}

pub fn verify_assets(seed: &Seed) -> Result<Value> {
    let cli = fs::symlink_metadata(&seed.public_cli).map_err(|_| "public CLI is missing")?;
    if !cli.is_file() || cli.len() != 328_459_544 || hash_file(&seed.public_cli, false)? != ARM_SHA
    {
        return Err("public CLI checksum or size differs".into());
    }
    if seed.helper_sha256.len() != 64 || hash_file(&seed.helper, false)? != seed.helper_sha256 {
        return Err("signed helper differs from its reviewed bytes".into());
    }
    let verified = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&seed.helper),
    )
    .map_err(|_| "cannot verify the existing helper signature")?;
    if !verified.status.success() {
        return Err("existing helper signature is invalid".into());
    }
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/linux-packages/arm64");
    if canonical(&seed.offline_packages)? != canonical(&expected)? {
        return Err("offline packages must match the daemon's compiled cache location".into());
    }
    cm_instance::OfflinePackages::in_directory(&seed.offline_packages)
        .map_err(|_| "offline packages are incomplete")?;
    let lock: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/linux-packages/arm64.json"
    )))
    .map_err(|_| "compiled package lock is invalid")?;
    let mut packages = Vec::new();
    for pin in lock["packages"]
        .as_array()
        .ok_or("invalid compiled package pins")?
    {
        let name = pin["file"]
            .as_str()
            .ok_or("invalid compiled package name")?;
        let path = seed.offline_packages.join(name);
        let digest = hash_file(&path, false)?;
        if pin["sha256"] != digest {
            return Err("offline package differs from its compiled pin".into());
        }
        packages.push(json!({"file": name, "sha256": digest}));
    }
    Ok(
        json!({"cliSha256": ARM_SHA, "helperSha256": seed.helper_sha256,
        "helperSignatureVerified": true, "offlinePackages": packages}),
    )
}

pub fn copy_helper(seed: &mut Seed) -> Result<()> {
    let destination = seed.fixture_root.join("cm-vmhelper");
    fs::copy(&seed.helper, &destination).map_err(|_| "private helper copy failed")?;
    if hash_file(&destination, false)? != seed.helper_sha256 {
        return Err("private helper copy differs from reviewed bytes".into());
    }
    fs::set_permissions(&destination, fs::Permissions::from_mode(0o500))
        .map_err(|_| "private helper permissions failed")?;
    let verified = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&destination),
    )
    .map_err(|_| "cannot verify the private helper copy")?;
    if !verified.status.success() {
        return Err("private helper signature is invalid".into());
    }
    seed.helper = destination;
    Ok(())
}

pub fn clone_base(seed: &Seed, paths: &Paths) -> Result<Value> {
    let image = ImageCache::new(
        seed.base_components.clone(),
        seed.fixture_root.join("unused-source-downloads"),
        ImageSource::default(),
    )
    .map_err(|_| "public image cache is invalid")?
    .current()
    .map_err(|_| "public image cache cannot be read")?
    .ok_or("public image cache is empty")?;
    if image.version != "20261001-2618"
        || image.disk_size != 3_221_225_472
        || hash_file(&image.disk, true)? != RAW_SHA512
    {
        return Err("source disk is not the reviewed public Debian arm64 base".into());
    }
    let metadata = image
        .disk
        .parent()
        .ok_or("invalid public base path")?
        .join("image.json");
    let bytes = fs::read(&metadata).map_err(|_| "public base metadata cannot be read")?;
    let info: Value =
        serde_json::from_slice(&bytes).map_err(|_| "public base metadata is invalid")?;
    if info["raw_checksum_verified"] != true || info["raw_sha512"] != RAW_SHA512 {
        return Err("public base checksum metadata differs".into());
    }
    let directory = paths.components_dir().join("linux").join(&image.version);
    fs::create_dir_all(&directory).map_err(|_| "private base cache cannot be created")?;
    cm_vm::disk::create_instance_disk(&image.disk, &directory.join("disk.raw"), image.disk_size)
        .map_err(|_| "public base clone failed")?;
    if hash_file(&directory.join("disk.raw"), true)? != RAW_SHA512
        || hash_file(&image.disk, true)? != RAW_SHA512
    {
        return Err("public base or its clone changed".into());
    }
    fs::write(directory.join("image.json"), bytes)
        .map_err(|_| "private base metadata write failed")?;
    fs::write(paths.components_dir().join("linux/current"), &image.version)
        .map_err(|_| "private base current write failed")?;
    Ok(json!({"version": image.version, "rawSha512": RAW_SHA512,
        "sourceUnchanged": true, "privateCloneVerified": true}))
}

pub fn write_connection(config: &Config) -> Result<()> {
    save(
        &config.fixture_root.join("acceptance-config.json"),
        &json!({
            "fixtureRoot": config.fixture_root, "nonce": config.nonce, "daemonDataDir": config.daemon_data_dir,
            "instance": config.instance, "project": config.project, "cliPath": config.cli_path,
            "cliSha256": config.cli_sha256, "runtimePlatform": config.runtime_platform
        }),
    )
}
