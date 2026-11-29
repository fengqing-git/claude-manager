use std::collections::BTreeSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use sha2::{Digest, Sha256};

const MANIFEST_LIMIT: u64 = 4 * 1024 * 1024;
const FILE_LIMIT: u64 = 256 * 1024 * 1024;
const TOTAL_LIMIT: u64 = 512 * 1024 * 1024;
const PACKAGE_VERSION: &str = "1.12.0";

#[derive(Deserialize)]
struct Manifest {
    v: u8,
    platform: String,
    node_version: String,
    package_version: String,
    files: Vec<Member>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    path: String,
    size: u64,
    sha256: String,
}

#[derive(Clone)]
pub(super) struct Bundle {
    pub(super) root: PathBuf,
    pub(super) node: PathBuf,
    pub(super) entry: PathBuf,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "built-in Chrome DevTools files are missing or invalid",
    )
}

fn linked(metadata: &fs::Metadata) -> bool {
    if metadata.file_type().is_symlink() {
        return true;
    }
    #[cfg(windows)]
    {
        cm_platform::is_reparse(metadata)
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(target_os = "macos")]
fn app() -> io::Result<PathBuf> {
    let program = std::env::current_exe()?;
    let app = program
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(invalid)?;
    if app.extension().is_none_or(|extension| extension != "app") {
        return Err(invalid());
    }
    Ok(app.to_owned())
}

pub(super) fn root() -> io::Result<PathBuf> {
    let program = std::env::current_exe()?;
    let folder = program.parent().ok_or_else(invalid)?;
    #[cfg(target_os = "macos")]
    let resources = folder.join("../Resources");
    #[cfg(not(target_os = "macos"))]
    let resources = folder.to_owned();
    Ok(resources.join("mcp/chrome-devtools"))
}

#[cfg(target_os = "macos")]
static VERIFIED: super::verified::Cache<Bundle> = super::verified::Cache::new();

impl Bundle {
    /// The installed bundle, verified in full unless nothing it was verified from changed
    /// since a recent verification: its files, the App's signature and its programs.
    #[cfg(target_os = "macos")]
    pub(super) fn installed() -> io::Result<Self> {
        let app = app()?;
        let contents = app.join("Contents");
        let trees = [
            root()?,
            contents.join("MacOS"),
            contents.join("_CodeSignature"),
        ];
        let single = [app.clone(), contents.join("Info.plist")];
        let before = super::verified::stamps(&trees, &single)?;
        if let Some(bundle) = VERIFIED.get(&before, std::time::Instant::now()) {
            return Ok(bundle);
        }
        let verified_at = std::time::Instant::now();
        let bundle = Self::verify_installed()?;
        let after = super::verified::stamps(&trees, &single)?;
        VERIFIED.put(before, &after, verified_at, bundle.clone());
        Ok(bundle)
    }

    #[cfg(not(target_os = "macos"))]
    pub(super) fn installed() -> io::Result<Self> {
        Self::verify_installed()
    }

    fn verify_installed() -> io::Result<Self> {
        #[cfg(windows)]
        let trusted = {
            let release = cm_runtime_service::windows::InstalledRelease::control_current()?;
            Some(release.read_verified_member(
                Path::new("mcp/chrome-devtools/manifest.json"),
                cm_runtime_service::manifest::Role::Data,
                MANIFEST_LIMIT as usize,
            )?)
        };
        #[cfg(not(windows))]
        let trusted: Option<Vec<u8>> = None;
        let bundle = Self::load(&root()?, trusted.as_deref())?;
        #[cfg(target_os = "macos")]
        {
            let signer = cm_platform::code_signature::SigningIdentity::current()?;
            signer.verify(&app()?)?;
            signer.verify(&bundle.node)?;
        }
        Ok(bundle)
    }

    pub(super) fn load(root: &Path, trusted_manifest: Option<&[u8]>) -> io::Result<Self> {
        if linked(&fs::symlink_metadata(root)?) {
            return Err(invalid());
        }
        let root = root.canonicalize()?;
        let bytes = read(&root.join("manifest.json"), MANIFEST_LIMIT)?;
        if trusted_manifest.is_some_and(|trusted| trusted != bytes) {
            return Err(invalid());
        }
        let manifest: Manifest = serde_json::from_slice(&bytes)?;
        let platform = if cfg!(windows) {
            "windows-x64"
        } else {
            "macos-arm64"
        };
        if manifest.v != 1
            || manifest.platform != platform
            || manifest.package_version != PACKAGE_VERSION
            || manifest.node_version != "22.23.4"
            || !(3..=4096).contains(&manifest.files.len())
        {
            return Err(invalid());
        }
        let mut names = BTreeSet::new();
        let mut folded = BTreeSet::new();
        let mut total = 0_u64;
        for member in manifest.files {
            let path = Path::new(&member.path);
            if member.path.contains(['\\', ':', '\0'])
                || !member.path.is_ascii()
                || !path
                    .components()
                    .all(|part| matches!(part, Component::Normal(_)))
                || member.path == "manifest.json"
                || !names.insert(member.path.clone())
                || !folded.insert(member.path.to_ascii_lowercase())
                || member.size == 0
                || member.size > FILE_LIMIT
                || member.sha256.len() != 64
                || !member
                    .sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            {
                return Err(invalid());
            }
            total = total
                .checked_add(member.size)
                .filter(|value| *value <= TOTAL_LIMIT)
                .ok_or_else(invalid)?;
            let file = root.join(path);
            if !file.canonicalize()?.starts_with(&root) {
                return Err(invalid());
            }
            verify_member(&file, &member)?;
        }
        let node = if cfg!(windows) { "node.exe" } else { "node" };
        if ![node, "cm-entry.mjs", "package/package.json"]
            .iter()
            .all(|path| names.contains(*path))
        {
            return Err(invalid());
        }
        names.insert("manifest.json".into());
        if inventory(&root, &root, 0)? != names {
            return Err(invalid());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if fs::metadata(root.join(node))?.permissions().mode() & 0o111 == 0 {
                return Err(invalid());
            }
        }
        let root = cm_platform::without_verbatim_prefix(&root);
        Ok(Self {
            node: root.join(node),
            entry: root.join("cm-entry.mjs"),
            root,
        })
    }
}

fn read(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || linked(&metadata) || metadata.len() > limit || metadata.len() == 0 {
        return Err(invalid());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let file = options.open(path)?;
    let before = file.metadata()?;
    if !before.is_file() || before.len() != metadata.len() {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    let after = fs::symlink_metadata(path)?;
    if bytes.len() as u64 != before.len()
        || before.modified()? != after.modified()?
        || after.len() != before.len()
    {
        return Err(invalid());
    }
    Ok(bytes)
}

fn inventory(root: &Path, folder: &Path, depth: usize) -> io::Result<BTreeSet<String>> {
    if depth > 16 {
        return Err(invalid());
    }
    let mut found = BTreeSet::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if linked(&fs::symlink_metadata(entry.path())?) {
            return Err(invalid());
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            found.extend(inventory(root, &entry.path(), depth + 1)?);
        } else if kind.is_file() {
            let relative = entry
                .path()
                .strip_prefix(root)
                .map_err(|_| invalid())?
                .to_string_lossy()
                .replace('\\', "/");
            found.insert(relative);
        } else {
            return Err(invalid());
        }
        if found.len() > 4097 {
            return Err(invalid());
        }
    }
    Ok(found)
}

fn verify_member(path: &Path, expected: &Member) -> io::Result<()> {
    let before = fs::symlink_metadata(path)?;
    if !before.is_file() || linked(&before) || before.len() != expected.size {
        return Err(invalid());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x00200000);
    }
    let mut file = options.open(path)?.take(expected.size + 1);
    let mut digest = Sha256::new();
    let mut count = 0_u64;
    let mut block = [0; 65536];
    loop {
        let size = file.read(&mut block)?;
        if size == 0 {
            break;
        }
        digest.update(&block[..size]);
        count += size as u64;
    }
    let actual = digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let after = fs::symlink_metadata(path)?;
    if count != expected.size
        || actual != expected.sha256
        || !after.is_file()
        || linked(&after)
        || before.modified()? != after.modified()?
        || before.len() != after.len()
    {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
#[path = "bundle_tests.rs"]
mod tests;
