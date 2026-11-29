//! Plugin packages kept in `<data>/monitor-plugins/<sha256>.zip`: downloaded from
//! `GET /v1/monitoring/plugins/{id}` with the sign-in the list used, kept only once their size
//! and SHA-256 match what the server signed, and checked against the package rules every
//! time one is handed out. Files no plugin of the latest list names are deleted.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_proto::ApiError;
use sha2::{Digest, Sha256};

use super::document::Plugin;
use super::package::{self, PackageError};
use crate::auth::client::Call;
use crate::auth::{Auth, read_private, remove_private, write_private};

/// A 16 MiB package over a slow line.
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, thiserror::Error)]
pub(crate) enum FetchError {
    #[error("the package could not be downloaded: {}", .0.message)]
    Download(ApiError),
    #[error("the downloaded package is not the one the server signed")]
    Mismatch,
    #[error("the package breaks a rule: {0}")]
    Package(#[from] PackageError),
    #[error("the package could not be kept on this computer: {0}")]
    Io(#[from] io::Error),
}

/// Where packages come from.
pub(crate) trait Download: Send + Sync + 'static {
    fn download(&self, plugin: &Plugin) -> impl Future<Output = Result<Vec<u8>, ApiError>> + Send;
}

/// The account server, on behalf of whoever is signed in.
pub(crate) struct Server(pub(crate) Arc<Auth>);

impl Download for Server {
    async fn download(&self, plugin: &Plugin) -> Result<Vec<u8>, ApiError> {
        let limit = usize::try_from(plugin.size).unwrap_or(usize::MAX);
        let call = Call::get(format!("/v1/monitoring/plugins/{}", plugin.id))
            .limit(limit)
            .timeout(DOWNLOAD_TIMEOUT);
        self.0.authed_bytes(call).await
    }
}

pub(crate) struct Cache<D> {
    folder: PathBuf,
    source: D,
}

impl<D: Download> Cache<D> {
    pub(crate) fn new(data: &Path, source: D) -> Self {
        Self {
            folder: data.join("monitor-plugins"),
            source,
        }
    }

    /// The plugin's package, checked: from this computer when kept here, else downloaded.
    pub(crate) async fn package(&self, plugin: &Plugin) -> Result<Bytes, FetchError> {
        let path = self.path(plugin);
        let expected = (plugin.size, plugin.sha256.clone());
        let kept = run_blocking(move || kept(&path, &expected)).await?;
        let bytes = match kept {
            Some(bytes) => bytes,
            None => {
                let bytes = self
                    .source
                    .download(plugin)
                    .await
                    .map_err(FetchError::Download)?;
                let (path, expected) = (self.path(plugin), (plugin.size, plugin.sha256.clone()));
                run_blocking(move || keep(&path, bytes, &expected)).await?
            }
        };
        let bytes = Bytes::from(bytes);
        let checked = bytes.clone();
        run_blocking(move || package::check(&checked).map_err(FetchError::Package)).await?;
        Ok(bytes)
    }

    /// Deletes every package other than those whose SHA-256 is in `keep`, and leftovers of
    /// downloads that were cut off.
    pub(crate) async fn prune(&self, keep: HashSet<String>) {
        let folder = self.folder.clone();
        let result = run_blocking(move || prune(&folder, &keep).map_err(FetchError::Io)).await;
        if let Err(error) = result {
            tracing::warn!(%error, "could not delete receiver plugin packages no longer used");
        }
    }

    fn path(&self, plugin: &Plugin) -> PathBuf {
        self.folder.join(format!("{}.zip", plugin.sha256))
    }
}

/// The kept package, if it is intact; a damaged one is deleted.
fn kept(path: &Path, (size, sha256): &(u64, String)) -> Result<Option<Vec<u8>>, FetchError> {
    let bytes = match read_private(path, package::MAX_SIZE) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => {
            remove_private(path)?;
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    if bytes.len() as u64 == *size && digest(&bytes) == *sha256 {
        return Ok(Some(bytes));
    }
    tracing::warn!("a kept receiver plugin package was damaged; downloading it again");
    remove_private(path)?;
    Ok(None)
}

/// `bytes`, once they are what was signed, written next to the others.
fn keep(
    path: &Path,
    bytes: Vec<u8>,
    (size, sha256): &(u64, String),
) -> Result<Vec<u8>, FetchError> {
    if bytes.len() as u64 != *size || digest(&bytes) != *sha256 {
        return Err(FetchError::Mismatch);
    }
    write_private(path, &bytes)?;
    Ok(bytes)
}

fn prune(folder: &Path, keep: &HashSet<String>) -> io::Result<()> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let is_kept = name
            .strip_suffix(".zip")
            .is_some_and(|sha256| keep.contains(sha256));
        let is_ours = name.ends_with(".zip") || (name.starts_with('.') && name.ends_with(".tmp"));
        if is_ours && !is_kept && !entry.file_type()?.is_dir() {
            remove_private(&entry.path())?;
        }
    }
    Ok(())
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

async fn run_blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, FetchError> + Send + 'static,
) -> Result<T, FetchError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| FetchError::Io(io::Error::other(error)))?
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Mutex;

    use cm_proto::ErrorCode;
    use ed25519_dalek::SigningKey;
    use uuid::Uuid;

    use super::*;
    use crate::auth::SigningKeys;
    use crate::monitoring::plugins::document::testing::{payload, sign};
    use crate::monitoring::plugins::document::verify;
    use crate::monitoring::plugins::package::testing::minimal;

    /// Packages by plugin id, counting downloads.
    #[derive(Default)]
    pub(crate) struct Packages {
        pub(crate) zips: Mutex<Vec<(Uuid, Vec<u8>)>>,
        pub(crate) downloads: Mutex<Vec<Uuid>>,
    }

    impl Download for Arc<Packages> {
        async fn download(&self, plugin: &Plugin) -> Result<Vec<u8>, ApiError> {
            self.downloads.lock().unwrap().push(plugin.id);
            self.zips
                .lock()
                .unwrap()
                .iter()
                .find(|(id, _)| *id == plugin.id)
                .map(|(_, zip)| zip.clone())
                .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such plugin"))
        }
    }

    /// A plugin as a verified list would carry it.
    pub(crate) fn plugin(id: Uuid, name: &str, zip: &[u8], hashes: &[&str]) -> Plugin {
        let key = SigningKey::from_bytes(&[5; 32]);
        let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
        let hashes = hashes.iter().map(|hash| (*hash).to_owned()).collect();
        let document = sign(&payload(id, name, zip, hashes), keys.ids()[0], &key);
        verify(vec![document], &keys, jiff::Timestamp::now())
            .plugins
            .remove(0)
    }

    fn files(folder: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn downloads_once_and_reuses_the_kept_package() {
        let data = tempfile::tempdir().unwrap();
        let zip = minimal("echo hi\n");
        let id = Uuid::new_v4();
        let packages = Arc::new(Packages::default());
        packages.zips.lock().unwrap().push((id, zip.clone()));
        let cache = Cache::new(data.path(), Arc::clone(&packages));
        let wanted = plugin(id, "cm-report", &zip, &[]);
        assert_eq!(cache.package(&wanted).await.unwrap(), zip);
        assert_eq!(cache.package(&wanted).await.unwrap(), zip);
        assert_eq!(packages.downloads.lock().unwrap().len(), 1);
        let folder = data.path().join("monitor-plugins");
        assert_eq!(files(&folder), [format!("{}.zip", wanted.sha256)]);
    }

    #[tokio::test]
    async fn refuses_a_download_that_is_not_what_was_signed() {
        let data = tempfile::tempdir().unwrap();
        let zip = minimal("echo hi\n");
        let id = Uuid::new_v4();
        let packages = Arc::new(Packages::default());
        packages
            .zips
            .lock()
            .unwrap()
            .push((id, minimal("echo evil\n")));
        let cache = Cache::new(data.path(), Arc::clone(&packages));
        let wanted = plugin(id, "cm-report", &zip, &[]);
        assert!(matches!(
            cache.package(&wanted).await,
            Err(FetchError::Mismatch)
        ));
        assert!(!data.path().join("monitor-plugins").exists());
        let missing = plugin(Uuid::new_v4(), "missing", &zip, &[]);
        assert!(matches!(
            cache.package(&missing).await,
            Err(FetchError::Download(_))
        ));
    }

    #[tokio::test]
    async fn downloads_again_when_the_kept_package_was_damaged() {
        let data = tempfile::tempdir().unwrap();
        let zip = minimal("echo hi\n");
        let id = Uuid::new_v4();
        let packages = Arc::new(Packages::default());
        packages.zips.lock().unwrap().push((id, zip.clone()));
        let cache = Cache::new(data.path(), Arc::clone(&packages));
        let wanted = plugin(id, "cm-report", &zip, &[]);
        cache.package(&wanted).await.unwrap();
        let path = data
            .path()
            .join("monitor-plugins")
            .join(format!("{}.zip", wanted.sha256));
        std::fs::write(&path, b"damaged").unwrap();
        assert_eq!(cache.package(&wanted).await.unwrap(), zip);
        assert_eq!(packages.downloads.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn checks_the_package_rules_before_handing_it_out() {
        let data = tempfile::tempdir().unwrap();
        let zip = b"not a zip at all".to_vec();
        let id = Uuid::new_v4();
        let packages = Arc::new(Packages::default());
        packages.zips.lock().unwrap().push((id, zip.clone()));
        let cache = Cache::new(data.path(), Arc::clone(&packages));
        let wanted = plugin(id, "cm-report", &zip, &[]);
        assert!(matches!(
            cache.package(&wanted).await,
            Err(FetchError::Package(PackageError::NotZip))
        ));
        assert!(matches!(
            cache.package(&wanted).await,
            Err(FetchError::Package(PackageError::NotZip))
        ));
        assert_eq!(
            packages.downloads.lock().unwrap().len(),
            1,
            "a signed package is kept even when it breaks a rule"
        );
    }

    #[tokio::test]
    async fn prunes_packages_no_plugin_names() {
        let data = tempfile::tempdir().unwrap();
        let packages = Arc::new(Packages::default());
        let cache = Cache::new(data.path(), Arc::clone(&packages));
        let (old, new) = (minimal("echo 1\n"), minimal("echo 2\n"));
        let (first, second) = (Uuid::new_v4(), Uuid::new_v4());
        packages.zips.lock().unwrap().push((first, old.clone()));
        packages.zips.lock().unwrap().push((second, new.clone()));
        let old = plugin(first, "old", &old, &[]);
        let new = plugin(second, "new", &new, &[]);
        cache.package(&old).await.unwrap();
        cache.package(&new).await.unwrap();
        let folder = data.path().join("monitor-plugins");
        std::fs::write(folder.join(format!(".{}.zip.0011.tmp", old.sha256)), b"cut").unwrap();
        std::fs::write(folder.join("notes.txt"), b"not ours").unwrap();
        cache.prune(HashSet::from([new.sha256.clone()])).await;
        assert_eq!(
            files(&folder),
            [format!("{}.zip", new.sha256), "notes.txt".into()]
        );
        cache.prune(HashSet::new()).await;
        assert_eq!(files(&folder), ["notes.txt"]);
        let empty = tempfile::tempdir().unwrap();
        Cache::new(&empty.path().join("none"), Arc::clone(&packages))
            .prune(HashSet::new())
            .await;
    }
}
