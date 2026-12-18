//! A release as the installer keeps it in memory: its signed document, checked again when it is
//! read from disk, and its manifest; and what the plugin is started with, made from them.

use std::path::Path;
use std::sync::Arc;

use cm_plugin_channel::official::windows::FLOATING_PERMISSION;
use cm_proto::{ApiError, PluginKind};

use super::checks::{self, Here, account_text};
use super::folder::read_folder_envelope;
use super::layout::{COMPILED, ENVELOPE};
use super::manifest::{Manifest, runnable};
use super::ports::{Launch, Program, Store};
use super::release::Release;
use super::service::{Installer, start_failed};
use super::state::Record;
use crate::app_store::PackageDocument;
use crate::auth::signed::Signed;
use crate::plugins::SignedFile;
use crate::plugins::account::AccountText;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Loaded {
    pub(crate) release: Release,
    pub(crate) document: PackageDocument,
    pub(crate) manifest: Manifest,
    /// What an account-level plugin gives its accounts' Claude.
    pub(crate) account_text: Option<Arc<AccountText>>,
}

impl Installer {
    /// Reads `release` of `record` from its folder, checking its kept document again: with the
    /// store's keys, or for a plugin loaded from a folder as the app wrote it.
    pub(super) async fn load(
        &self,
        record: &Record,
        release: Release,
    ) -> Result<Arc<Loaded>, String> {
        let folder = self.layout.release(&record.id, release);
        let store = Arc::clone(&self.store);
        let kept = Kept {
            id: record.id.clone(),
            slug: record.package_slug().to_owned(),
            runs_as: record.dev.as_ref().map(|_| record.slug.clone()),
        };
        let here = self.here;
        tokio::task::spawn_blocking(move || read(&*store, &kept, release, &folder, here))
            .await
            .map_err(|_| "reading the release stopped".to_owned())?
            .map(Arc::new)
    }

    /// What `record` runs as with `loaded`, its signed document deciding what it may do.
    pub(super) fn launch(&self, record: &Record, loaded: &Loaded) -> Result<Launch, ApiError> {
        let folder = self.layout.release(&record.id, loaded.release);
        let program = if loaded.document.native {
            let path = runnable(&loaded.manifest, self.here.target)
                .ok_or_else(|| start_failed("no program for this computer"))?;
            let listed = loaded.document.files.iter().find(|file| file.path == path);
            let listed =
                listed.ok_or_else(|| start_failed("its signed document lists no such program"))?;
            Program::Native {
                executable: folder.join(&path),
                signed: SignedFile {
                    size: listed.size,
                    sha256: listed.sha256.clone(),
                },
            }
        } else {
            Program::Wasm {
                component: folder.join(COMPILED),
            }
        };
        let accounts = match loaded.document.kind {
            PluginKind::Account => record.accounts.clone(),
            PluginKind::App => Vec::new(),
        };
        Ok(Launch {
            id: record.id.clone(),
            slug: record.slug.clone(),
            name: loaded.manifest.name.clone(),
            names: loaded.manifest.names.clone(),
            version: loaded.document.version.clone(),
            program,
            kind: loaded.document.kind,
            tier: loaded.document.developer.tier,
            permissions: granted(&loaded.document, &loaded.manifest),
            domains: loaded.document.network.clone(),
            accounts,
            data: self.layout.data(&record.id),
            pages: loaded.manifest.page_ids(),
            floating: if may_float(&loaded.document) {
                loaded.manifest.floating_pages()
            } else {
                Vec::new()
            },
            account_text: loaded.account_text.clone(),
        })
    }

    /// Starts `record` as `loaded`, with its data folder there; while nobody is signed in it
    /// waits for someone to be (`members.rs`).
    pub(super) async fn run(&self, record: &Record, loaded: &Loaded) -> Result<(), String> {
        if !self.may_run() {
            return Ok(());
        }
        let launch = self.launch(record, loaded).map_err(|error| error.message)?;
        let data = launch.data.clone();
        tokio::task::spawn_blocking(move || cm_platform::create_private_dir(&data))
            .await
            .map_err(|_| "making its data folder stopped".to_owned())?
            .map_err(|error| format!("could not make its data folder: {error}"))?;
        let started = self.runner.start(launch).await;
        // After a failed start it is tried again until stopped, so it is followed either way.
        self.follow_status(&record.id);
        started
    }
}

/// Whether the plugin may show its pages above all other windows. Without the permission, a
/// page that would float is an ordinary one.
pub(crate) fn may_float(document: &PackageDocument) -> bool {
    document
        .permissions
        .iter()
        .any(|listed| listed == FLOATING_PERMISSION)
}

/// The document's permissions and those it implies: `storage` always, `network` with hosts,
/// `ui` with pages.
pub(crate) fn granted(document: &PackageDocument, manifest: &Manifest) -> Vec<String> {
    let mut permissions = document.permissions.clone();
    let mut imply = |permission: &str| {
        if !permissions.iter().any(|listed| listed == permission) {
            permissions.push(permission.to_owned());
        }
    };
    imply("storage");
    if !document.network.is_empty() {
        imply("network");
    }
    if !manifest.placements().is_empty() {
        imply("ui");
    }
    permissions
}

/// What is installed of a plugin, to read a release of it.
struct Kept {
    id: String,
    /// As its package says.
    slug: String,
    /// What a plugin loaded from a folder runs as.
    runs_as: Option<String>,
}

fn read(
    store: &dyn Store,
    kept: &Kept,
    release: Release,
    folder: &Path,
    here: Here,
) -> Result<Loaded, String> {
    let bytes = std::fs::read(folder.join(ENVELOPE))
        .map_err(|error| format!("its signed document can't be read: {error}"))?;
    let document = if kept.runs_as.is_some() {
        read_folder_envelope(&bytes)
            .ok_or_else(|| "the document kept with it is damaged".to_owned())?
    } else {
        let envelope: Signed = serde_json::from_slice(&bytes)
            .map_err(|_| "its signed document is damaged".to_owned())?;
        store
            .verify(&envelope)
            .map_err(|error| format!("its signed document did not verify: {}", error.message))?
    };
    if document.plugin != kept.id
        || Release::new(&document.version, document.build) != Some(release)
    {
        return Err("its signed document is of another release".to_owned());
    }
    checks::check(&document, &kept.slug, None, here).map_err(|error| error.message)?;
    let manifest = Manifest::read(folder, &document).map_err(|error| error.message)?;
    let program = if document.native {
        runnable(&manifest, here.target).ok_or("no program for this computer")?
    } else {
        COMPILED.to_owned()
    };
    if !folder.join(&program).is_file() {
        return Err(format!("{program} is missing"));
    }
    let mut account_text = account_text(folder).map_err(|error| error.message)?;
    if let Some(slug) = &kept.runs_as {
        account_text = account_text.map(|text| Arc::new(text.renamed(slug)));
    }
    Ok(Loaded {
        release,
        document,
        manifest,
        account_text,
    })
}
