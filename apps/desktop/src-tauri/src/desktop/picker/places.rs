//! Where the picker starts: this computer's usual places, the account's shared folders, and
//! Linux's home; plus the folder Claude Desktop suggested, when it is a shared one.

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::method::{FolderList, InstanceList};
use cm_proto::{ApiError, FolderState};
use serde::Serialize;
use tauri::AppHandle;

use super::shown;
use crate::desktop::files::Shares;
use crate::link::DaemonLink;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Places {
    /// The account's name, for "shared with …".
    account: String,
    /// A folder of this computer to open first, if Claude Desktop suggested a shared one.
    start: Option<String>,
    computer: Vec<Place>,
    shared: Vec<SharedPlace>,
    linux_home: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum PlaceKind {
    Home,
    Desktop,
    Documents,
    Downloads,
    Volume,
}

#[derive(Debug, Serialize)]
pub(super) struct Place {
    kind: PlaceKind,
    name: String,
    path: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct SharedPlace {
    name: String,
    path: String,
    read_only: bool,
    available: bool,
}

pub(super) async fn places(
    app: &AppHandle,
    link: &DaemonLink,
    instance: InstanceId,
    suggested: Option<String>,
    linux_home: String,
) -> Result<Places, ApiError> {
    // The account's folders are another computer's then: only Linux's own can be chosen here.
    if link.is_remote() {
        return Ok(Places {
            account: account_name(link, instance).await,
            start: None,
            computer: Vec::new(),
            shared: Vec::new(),
            linux_home,
        });
    }
    // Without the daemon (the development socket) this computer's places still work.
    let folders = link
        .call_typed::<FolderList>(())
        .await
        .inspect_err(|error| tracing::debug!(code = %error.code, "no shared folders to offer"))
        .unwrap_or_default();
    let mut shared: Vec<SharedPlace> = folders
        .into_iter()
        .filter(|folder| {
            folder.instances.contains(&instance) || folder.workspace_of == Some(instance)
        })
        .map(|folder| SharedPlace {
            name: base_name(&folder.path),
            read_only: folder.read_only.contains(&instance),
            available: folder.state == FolderState::Ok,
            path: folder.path,
        })
        .collect();
    shared.sort_by_key(|place| place.name.to_lowercase());
    let account = account_name(link, instance).await;
    let shares = Shares::of(link, instance).await;
    let known = known_folders(app);
    let (computer, start) = tokio::task::spawn_blocking(move || {
        let start = suggested.and_then(|linux| start_folder(&linux, &shares));
        (computer_places(known), start)
    })
    .await
    .map_err(|_| ApiError::internal("this computer's folders could not be read"))?;
    Ok(Places {
        account,
        start,
        computer,
        shared,
        linux_home,
    })
}

async fn account_name(link: &DaemonLink, instance: InstanceId) -> String {
    link.call_typed::<InstanceList>(())
        .await
        .ok()
        .and_then(|views| {
            views
                .into_iter()
                .find(|view| view.instance.id == instance)
                .map(|view| view.instance.name.to_string())
        })
        .unwrap_or_default()
}

/// Claude Desktop's suggestion, if it is a folder of this computer the account shares.
fn start_folder(linux: &str, shares: &Shares) -> Option<String> {
    let host = cm_model::host_path(linux)?;
    let resolved = std::fs::canonicalize(host).ok()?;
    (resolved.is_dir() && shares.contains(&resolved)).then(|| shown(&resolved))
}

/// The usual places, as the system names them: home, Desktop, Documents, Downloads.
fn known_folders(app: &AppHandle) -> Vec<(PlaceKind, PathBuf)> {
    let Ok(home) = cm_client::user_home_dir() else {
        return Vec::new();
    };
    let mut known = vec![(PlaceKind::Home, home.clone())];
    #[cfg(windows)]
    {
        use tauri::Manager as _;
        // Windows may keep these elsewhere (OneDrive); the system knows where.
        let paths = app.path();
        for (kind, path) in [
            (PlaceKind::Desktop, paths.desktop_dir()),
            (PlaceKind::Documents, paths.document_dir()),
            (PlaceKind::Downloads, paths.download_dir()),
        ] {
            if let Ok(path) = path {
                known.push((kind, path));
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        known.extend([
            (PlaceKind::Desktop, home.join("Desktop")),
            (PlaceKind::Documents, home.join("Documents")),
            (PlaceKind::Downloads, home.join("Downloads")),
        ]);
    }
    known
}

/// Places that exist, then external disks; blocking.
fn computer_places(known: Vec<(PlaceKind, PathBuf)>) -> Vec<Place> {
    let mut places: Vec<Place> = known
        .into_iter()
        .filter(|(_, path)| path.is_dir())
        .map(|(kind, path)| Place {
            kind,
            name: base_name(&shown(&path)),
            path: shown(&path),
        })
        .collect();
    places.extend(volumes().into_iter().map(|path| Place {
        kind: PlaceKind::Volume,
        name: volume_name(&path),
        path: shown(&path),
    }));
    places
}

/// Other disks: what `/Volumes` holds besides the startup disk's link to `/`.
#[cfg(not(windows))]
fn volumes() -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir("/Volumes") else {
        return Vec::new();
    };
    let mut volumes: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            !name.starts_with('.')
                && !name.starts_with("com.apple.")
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .map(|entry| entry.path())
        .collect();
    volumes.sort();
    volumes
}

#[cfg(windows)]
fn volumes() -> Vec<PathBuf> {
    super::drives::local_drives()
}

fn volume_name(path: &Path) -> String {
    #[cfg(windows)]
    {
        shown(path).trim_end_matches('\\').to_owned()
    }
    #[cfg(not(windows))]
    {
        base_name(&shown(path))
    }
}

fn base_name(path: &str) -> String {
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop::files::tests::shares;

    #[test]
    fn starts_in_a_suggested_folder_only_when_it_is_shared() {
        let root = tempfile::tempdir().unwrap();
        let shared = root.path().join("shared");
        std::fs::create_dir_all(shared.join("project")).unwrap();
        std::fs::create_dir(root.path().join("private")).unwrap();
        let linux = |path: &Path| cm_model::guest_path(&std::fs::canonicalize(path).unwrap());
        let shares = shares(&[&shared]);
        let project = linux(&shared.join("project")).unwrap();
        assert_eq!(
            start_folder(&project, &shares),
            Some(shown(
                &std::fs::canonicalize(shared.join("project")).unwrap()
            ))
        );
        let private = linux(&root.path().join("private")).unwrap();
        assert_eq!(start_folder(&private, &shares), None);
        assert_eq!(start_folder("/home/ann", &shares), None);
    }

    #[test]
    fn lists_only_places_that_exist() {
        let root = tempfile::tempdir().unwrap();
        let places = computer_places(vec![
            (PlaceKind::Home, root.path().to_path_buf()),
            (PlaceKind::Desktop, root.path().join("Desktop")),
        ]);
        assert!(places.iter().any(|place| place.kind == PlaceKind::Home));
        assert!(!places.iter().any(|place| place.kind == PlaceKind::Desktop));
    }
}
