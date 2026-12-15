//! Getting a release ready beside the installed ones: download the zip, check it again against the
//! signed document, unpack it file by file into `.staging/`, compile its component or mark its
//! program runnable, keep its signed document, and move the folder into place in one rename.
//! Whatever stops it leaves nothing that counts as installed.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_proto::{ApiError, PluginPhase};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use super::checks::{account_text, invalid, limits};
use super::folder::{FolderPackage, folder_envelope};
use super::layout::{COMPILED, ENVELOPE, publish, remove_tree, sync_dir, write_new};
use super::loaded::Loaded;
use super::manifest::{COMPONENT, Manifest, runnable};
use super::release::Release;
use super::service::{Installer, cancelled, io_failed, start_failed};
use super::unpack::{Listed, UnpackError, hex, unpack};
use crate::app_store::{PackageDocument, StorePackage};
use crate::plugins::account::AccountText;

/// Where a release comes from.
#[derive(Clone, Copy)]
pub(super) enum Source<'a> {
    /// The store's signed package, downloaded.
    Store(&'a StorePackage),
    /// A package `cm-plugin` made from a folder on this computer, with the document the app
    /// wrote for it: checked, unpacked and run the same way, only nobody signed it.
    Folder(&'a FolderPackage),
}

impl Source<'_> {
    fn document(&self) -> &PackageDocument {
        match self {
            Self::Store(package) => &package.document,
            Self::Folder(package) => &package.document,
        }
    }

    /// The slug progress events go by: none for a plugin loaded from a folder, which developer
    /// mode shows itself and which must not seem to be the store plugin of its slug.
    fn shown_slug(&self) -> Option<&str> {
        match self {
            Self::Store(package) => Some(&package.document.slug),
            Self::Folder(_) => None,
        }
    }
}

impl Installer {
    /// Puts `release` from `source` in place, ready to start.
    pub(super) async fn prepare(
        &self,
        source: Source<'_>,
        release: Release,
        cancel: &CancellationToken,
    ) -> Result<Arc<Loaded>, ApiError> {
        let document = source.document();
        let total = document.package.size;
        let zip = match source {
            Source::Store(package) => self.download(package, cancel).await?,
            Source::Folder(package) => Downloaded::Kept(package.zip.clone()),
        };
        let unpacked = self.unpack_checked(source, zip.path(), cancel).await;
        // A package that downloaded whole is not needed again, whatever became of it.
        if let Downloaded::Fresh { folder, .. } = zip {
            let _ = blocking(move || {
                remove_tree(&folder).map_err(|e| io_failed("could not clean up", &e))
            })
            .await;
        }
        let (staged, manifest, account_text) = unpacked?;

        self.phase(source, PluginPhase::Preparing, total).await;
        if document.native {
            let program = runnable(&manifest, self.here.target)
                .ok_or_else(|| start_failed("no program for this computer"))?;
            let program = staged.path().join(program);
            blocking(move || make_runnable(&program)).await?;
        } else {
            let component = staged.path().join(COMPONENT);
            let compiled = staged.path().join(COMPILED);
            tokio::select! {
                biased;
                () = cancel.cancelled() => return Err(cancelled()),
                compiled = self.compiler.precompile(&component, &compiled) => compiled.map_err(|reason| {
                    self.note(&document.plugin, cm_proto::PluginLogLevel::Error, format!("could not compile {release}: {reason}"));
                    start_failed("compile")
                })?,
            }
        }
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let envelope = match source {
            Source::Store(package) => serde_json::to_vec(&package.envelope),
            Source::Folder(package) => folder_envelope(&package.document),
        }
        .map_err(|_| ApiError::internal("could not keep the package's document"))?;
        let target = self.layout.release(&document.plugin, release);
        let native = document.native;
        blocking(move || {
            put_in_place(staged, &envelope, native, &target)
                .map_err(|error| io_failed("could not put the plugin in place", &error))
        })
        .await?;
        Ok(Arc::new(Loaded {
            release,
            document: document.clone(),
            manifest,
            account_text,
        }))
    }

    /// Downloads the store's package into `.downloads/`.
    async fn download(
        &self,
        package: &StorePackage,
        cancel: &CancellationToken,
    ) -> Result<Downloaded, ApiError> {
        let document = &package.document;
        let slug = document.slug.as_str();
        let total = document.package.size;
        self.progress
            .phase(&self.events, slug, PluginPhase::Downloading, total)
            .await;
        let downloads = self.layout.download(&document.package.sha256);
        let folder = downloads.clone();
        blocking(move || {
            cm_platform::create_private_dir(&folder)
                .map_err(|_| ApiError::internal("could not make a folder to download into"))
        })
        .await?;
        let report =
            |received: u64, total: u64| self.progress.bytes(&self.events, slug, received, total);
        let zip = tokio::select! {
            biased;
            () = cancel.cancelled() => return Err(cancelled()),
            zip = self.store.download(package, &downloads, &report) => zip?,
        };
        Ok(Downloaded::Fresh {
            zip,
            folder: downloads,
        })
    }

    async fn phase(&self, source: Source<'_>, phase: PluginPhase, total: u64) {
        if let Some(slug) = source.shown_slug() {
            self.progress.phase(&self.events, slug, phase, total).await;
        }
    }

    /// Checks the zip again and unpacks it into a new folder in `.staging/`.
    async fn unpack_checked(
        &self,
        source: Source<'_>,
        zip: &Path,
        cancel: &CancellationToken,
    ) -> Result<(tempfile::TempDir, Manifest, Option<Arc<AccountText>>), ApiError> {
        let document = source.document();
        let total = document.package.size;
        self.phase(source, PluginPhase::Verifying, total).await;
        let checked = {
            let (zip, document, cancel) = (zip.to_owned(), document.clone(), cancel.clone());
            blocking(move || check_zip(&zip, &document, &cancel)).await
        };
        checked?;
        self.phase(source, PluginPhase::Unpacking, total).await;
        let staged = self
            .layout
            .new_staging()
            .map_err(|error| io_failed("could not make a folder to unpack into", &error))?;
        let runs_as = match source {
            Source::Store(_) => None,
            Source::Folder(package) => Some(package.slug.clone()),
        };
        let (zip, document, cancel) = (zip.to_owned(), document.clone(), cancel.clone());
        blocking(move || {
            let listed: Vec<Listed<'_>> = document
                .files
                .iter()
                .map(|file| Listed {
                    path: &file.path,
                    size: file.size,
                    sha256: &file.sha256,
                })
                .collect();
            unpack(
                &zip,
                staged.path(),
                &listed,
                limits(document.developer.tier),
                &cancel,
            )
            .map_err(unpack_failed)?;
            let manifest = Manifest::read(staged.path(), &document)?;
            let mut account_text = account_text(staged.path())?;
            if let Some(slug) = runs_as {
                account_text = account_text.map(|text| Arc::new(text.renamed(&slug)));
            }
            Ok((staged, manifest, account_text))
        })
        .await
    }
}

/// The zip a release unpacks from.
enum Downloaded {
    /// Downloaded into its own folder, deleted once unpacked.
    Fresh { zip: PathBuf, folder: PathBuf },
    /// A file someone else keeps.
    Kept(PathBuf),
}

impl Downloaded {
    fn path(&self) -> &Path {
        match self {
            Self::Fresh { zip, .. } | Self::Kept(zip) => zip,
        }
    }
}

/// The zip is the one the document signed: its size and SHA-256 (point 5), checked here again
/// rather than trusted from the download.
fn check_zip(
    zip: &Path,
    document: &PackageDocument,
    cancel: &CancellationToken,
) -> Result<(), ApiError> {
    let differs = || invalid("differs", "the package is not the one its document signed");
    let mut file =
        File::open(zip).map_err(|error| io_failed("could not open the package", &error))?;
    let size = file
        .metadata()
        .map_err(|error| io_failed("could not read the package", &error))?
        .len();
    if size != document.package.size {
        return Err(differs());
    }
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(cancelled());
        }
        let read = file
            .read(&mut buffer)
            .map_err(|error| io_failed("could not read the package", &error))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    if hex(&hasher.finalize()) == document.package.sha256 {
        Ok(())
    } else {
        Err(differs())
    }
}

/// Keeps the signed document beside the files, makes everything last, and moves the folder
/// into place.
fn put_in_place(
    staged: tempfile::TempDir,
    envelope: &[u8],
    native: bool,
    target: &Path,
) -> std::io::Result<()> {
    write_new(&staged.path().join(ENVELOPE), envelope)?;
    if !native {
        File::open(staged.path().join(COMPILED))?.sync_all()?;
    }
    sync_dir(staged.path())?;
    publish(staged, target)
}

fn unpack_failed(error: UnpackError) -> ApiError {
    if let Some(reason) = error.reason() {
        return invalid(reason, "the package does not match its signed document");
    }
    match error {
        UnpackError::Io(error) => io_failed("could not unpack the plugin", &error),
        _ => cancelled(),
    }
}

/// The zip's own permissions never count (point 6): the app marks the program runnable, for
/// its owner only.
fn make_runnable(program: &Path) -> Result<(), ApiError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(program, std::fs::Permissions::from_mode(0o700))
            .map_err(|error| io_failed("could not make the program runnable", &error))?;
    }
    #[cfg(not(unix))]
    let _ = program;
    Ok(())
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, ApiError> + Send + 'static,
) -> Result<T, ApiError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| ApiError::internal("a file task stopped"))?
}
