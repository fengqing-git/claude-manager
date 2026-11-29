//! Where the running app is on disk, and whether it can be replaced there. An update replaces
//! the bundle on disk: for a translocated copy that is its original, never the copy itself,
//! which macOS keeps on a read-only mount.

use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};

use cm_proto::{ApiError, ErrorCode};
use nix::unistd::{AccessFlags, access};
use serde::Serialize;

use super::relocate::Plan;
use super::translocation::{Translocation, translocation};

/// The folder moving the app puts it in.
pub(super) const APPLICATIONS: &str = "/Applications";
/// Its name there, whatever the downloaded copy is called.
const APP_NAME: &str = "Claude Manager.app";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Location {
    /// The bundle this program runs from: a translocated copy, when macOS made one.
    pub(super) running: PathBuf,
    /// The bundle on disk, which an update replaces.
    pub(super) bundle: PathBuf,
    pub(super) is_translocated: bool,
}

/// The running app's location, as the interface shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AppLocation {
    path: String,
    is_translocated: bool,
    /// The folder the app runs from can be written; never for a translocated copy. The original's
    /// folder isn't probed here: in Downloads that alone can make macOS ask for access.
    is_writable: bool,
    /// Where moving the app would put it, or the copy already there that opens instead.
    applications: Option<String>,
    settle: SettleKind,
}

/// What getting the app into an Applications folder takes, as the interface offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SettleKind {
    /// Copy it into `applications` and open it from there.
    Move,
    /// It is in an Applications folder already, run translocated: open it there without its
    /// quarantine.
    Reopen,
    /// `applications` holds the same or a newer version: open that one.
    Open,
    /// Only the person can: nowhere can be written, or another app has its name there.
    Manual,
}

impl Location {
    /// The running app's location, when it runs from an `.app` bundle.
    pub(super) fn current() -> Option<Self> {
        let running = running_bundle()?;
        let translocated = translocation(&running);
        let location = Self::resolve(running, translocated);
        if location.is_translocated {
            tracing::info!(
                running = %location.running.display(),
                bundle = %location.bundle.display(),
                "macOS runs this app from a translocated copy"
            );
        }
        Some(location)
    }

    pub(super) fn resolve(running: PathBuf, translocated: Translocation) -> Self {
        match translocated {
            Translocation::None => Self {
                bundle: running.clone(),
                running,
                is_translocated: false,
            },
            Translocation::Of(original) => Self {
                bundle: original
                    .filter(|original| is_bundle_path(original))
                    .unwrap_or_else(|| running.clone()),
                running,
                is_translocated: true,
            },
        }
    }

    /// Whether the app runs from an Applications folder, the system's or the person's own, where
    /// macOS left it in place: the only places it starts from.
    pub(super) fn is_settled(&self, home: Option<&Path>) -> bool {
        !self.is_translocated && in_applications(&self.bundle, home)
    }

    pub(super) fn view(&self, plan: &Plan) -> AppLocation {
        AppLocation {
            path: self.bundle.to_string_lossy().into_owned(),
            is_translocated: self.is_translocated,
            is_writable: self.running.parent().is_some_and(is_writable),
            applications: plan
                .destination()
                .map(|destination| destination.to_string_lossy().into_owned()),
            settle: plan.kind(),
        }
    }
}

/// Where moving `bundle` into `applications` puts it: nowhere when it is already in that
/// folder or the folder can't be written.
pub(super) fn move_destination(bundle: &Path, applications: &Path) -> Option<PathBuf> {
    destination_in(applications, bundle, false)
}

/// Like [`move_destination`]; a `folder` that isn't there yet counts when `may_create` and
/// the folder it would go in can be written (the person's own `~/Applications`).
pub(super) fn destination_in(folder: &Path, bundle: &Path, may_create: bool) -> Option<PathBuf> {
    let canonical = match std::fs::canonicalize(folder) {
        Ok(canonical) => canonical,
        Err(error) if may_create && error.kind() == io::ErrorKind::NotFound => {
            let parent = std::fs::canonicalize(folder.parent()?).ok()?;
            let name = folder.file_name()?;
            return is_writable(&parent).then(|| parent.join(name).join(APP_NAME));
        }
        Err(_) => return None,
    };
    let here = bundle
        .parent()
        .and_then(|parent| std::fs::canonicalize(parent).ok());
    (here.as_deref() != Some(canonical.as_path()) && is_writable(&canonical))
        .then(|| canonical.join(APP_NAME))
}

/// Whether `bundle` is inside `/Applications` or `~/Applications`, at any depth.
pub(super) fn in_applications(bundle: &Path, home: Option<&Path>) -> bool {
    let real = |path: &Path| std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let bundle = real(bundle);
    let mut folders = vec![PathBuf::from(APPLICATIONS)];
    folders.extend(home.map(|home| home.join("Applications")));
    folders.iter().any(|folder| {
        let folder = real(folder);
        bundle != folder && bundle.starts_with(&folder)
    })
}

/// Whether a failure to write next to the app means the place refuses changes: a read-only
/// volume, a folder this user can't change, or macOS's privacy protection saying no.
pub(super) fn refuses_changes(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::ReadOnlyFilesystem | io::ErrorKind::PermissionDenied
    )
}

/// `bundle` can't be replaced where it is; moving it into `applications` may help.
pub(super) fn read_only(bundle: &Path, applications: &Path, error: &io::Error) -> ApiError {
    let error = ApiError::new(
        ErrorCode::UpdateLocationReadOnly,
        format!("the app's folder can't be changed: {error}"),
    )
    .with_param("path", bundle.display());
    match move_destination(bundle, applications) {
        Some(destination) => error.with_param("applications", destination.display()),
        None => error,
    }
}

pub(super) fn is_writable(folder: &Path) -> bool {
    access(folder, AccessFlags::W_OK | AccessFlags::X_OK).is_ok()
}

fn is_bundle_path(path: &Path) -> bool {
    path.is_absolute() && path.extension() == Some(OsStr::new("app"))
}

/// The `.app` this program runs from, when it does.
fn running_bundle() -> Option<PathBuf> {
    bundle_of(&std::env::current_exe().ok()?)
}

/// The `.app` whose `Contents/MacOS/` holds `program`, by its real path.
pub(super) fn bundle_of(program: &Path) -> Option<PathBuf> {
    let program = std::fs::canonicalize(program).unwrap_or_else(|_| program.to_owned());
    let bundle = program.parent()?.parent()?.parent()?;
    (bundle.extension() == Some(OsStr::new("app"))
        && program.parent()?.file_name() == Some(OsStr::new("MacOS")))
    .then(|| bundle.to_owned())
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::super::relocate::Plan;
    use super::*;

    const TRANSLOCATED: &str =
        "/private/var/folders/n9/x/T/AppTranslocation/9F8F/d/Claude Manager.app";

    fn set_mode(path: &Path, mode: u32) {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn only_an_app_left_in_an_applications_folder_is_settled() {
        let temporary = tempfile::tempdir().unwrap();
        // The bundles below don't exist, so they can't be resolved: a home whose path runs
        // through a link (macOS's /var/folders is /private/var/folders) would never match.
        let home = std::fs::canonicalize(temporary.path()).unwrap();
        let own = home.join("Applications");
        std::fs::create_dir_all(own.join("Tools")).unwrap();
        let settled = |bundle: PathBuf, translocated: bool| {
            let location = Location {
                running: bundle.clone(),
                bundle,
                is_translocated: translocated,
            };
            location.is_settled(Some(&home))
        };
        assert!(settled(
            PathBuf::from("/Applications/Claude Manager.app"),
            false
        ));
        assert!(settled(
            PathBuf::from("/Applications/Work/Claude Manager.app"),
            false
        ));
        assert!(settled(own.join("Claude Manager.app"), false));
        assert!(settled(own.join("Tools/Claude Manager.app"), false));
        assert!(!settled(
            PathBuf::from("/Applications/Claude Manager.app"),
            true
        ));
        assert!(!settled(home.join("Downloads/Claude Manager.app"), false));
        assert!(!settled(
            PathBuf::from("/ApplicationsOld/Claude Manager.app"),
            false
        ));
        assert!(!settled(
            PathBuf::from("/Volumes/Claude Manager/Claude Manager.app"),
            false
        ));
        assert!(!settled(PathBuf::from(TRANSLOCATED), true));
        assert!(!in_applications(Path::new("/Applications"), None));
    }

    #[test]
    fn a_translocated_app_is_replaced_at_its_original() {
        let original = PathBuf::from("/Users/someone/Downloads/Claude Manager.app");
        let location = Location::resolve(
            PathBuf::from(TRANSLOCATED),
            Translocation::Of(Some(original.clone())),
        );
        assert_eq!(location.bundle, original);
        assert_eq!(location.running, Path::new(TRANSLOCATED));
        assert!(location.is_translocated);
    }

    #[test]
    fn an_app_that_was_not_translocated_is_replaced_where_it_runs() {
        let running = PathBuf::from("/Applications/Claude Manager.app");
        let location = Location::resolve(running.clone(), Translocation::None);
        assert_eq!(location.bundle, running);
        assert_eq!(location.running, running);
        assert!(!location.is_translocated);
    }

    #[test]
    fn an_original_macos_cannot_name_leaves_only_the_copy() {
        for original in [
            None,
            Some(PathBuf::from("Downloads/Claude Manager.app")),
            Some(PathBuf::from("/Users/someone/Downloads")),
        ] {
            let location =
                Location::resolve(PathBuf::from(TRANSLOCATED), Translocation::Of(original));
            assert_eq!(location.bundle, Path::new(TRANSLOCATED));
            assert!(location.is_translocated);
        }
    }

    #[test]
    fn moving_goes_into_a_writable_applications_folder_the_app_is_not_in() {
        let dir = tempfile::tempdir().unwrap();
        let applications = dir.path().join("Applications");
        let downloads = dir.path().join("Downloads");
        std::fs::create_dir_all(&applications).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        let canonical = std::fs::canonicalize(&applications).unwrap();

        let downloaded = downloads.join("Claude Manager 2.app");
        assert_eq!(
            move_destination(&downloaded, &applications),
            Some(canonical.join("Claude Manager.app"))
        );
        let installed = applications.join("Claude Manager.app");
        assert_eq!(move_destination(&installed, &applications), None);
        assert_eq!(
            move_destination(&downloaded, &dir.path().join("missing")),
            None
        );

        set_mode(&applications, 0o555);
        assert_eq!(move_destination(&downloaded, &applications), None);
        set_mode(&applications, 0o755);
    }

    #[test]
    fn the_interface_sees_where_the_app_is_and_what_moving_it_takes() {
        let dir = tempfile::tempdir().unwrap();
        let applications = dir.path().join("Applications");
        let downloads = dir.path().join("Downloads");
        std::fs::create_dir_all(&applications).unwrap();
        std::fs::create_dir_all(&downloads).unwrap();
        let original = downloads.join("Claude Manager.app");
        let location = Location::resolve(
            PathBuf::from(TRANSLOCATED),
            Translocation::Of(Some(original.clone())),
        );
        let destination = applications.join("Claude Manager.app");
        assert_eq!(
            location.view(&Plan::Move(destination.clone())),
            AppLocation {
                path: original.to_string_lossy().into_owned(),
                is_translocated: true,
                is_writable: false,
                applications: Some(destination.to_string_lossy().into_owned()),
                settle: SettleKind::Move,
            }
        );
        let reopen = location.view(&Plan::Reopen(original.clone()));
        assert_eq!(
            (reopen.settle, reopen.applications),
            (SettleKind::Reopen, None)
        );
        let open = location.view(&Plan::Open(destination.clone()));
        assert_eq!(open.settle, SettleKind::Open);
        assert_eq!(open.applications.as_deref(), destination.to_str());
        let manual = location.view(&Plan::Manual("test"));
        assert_eq!(
            (manual.settle, manual.applications),
            (SettleKind::Manual, None)
        );

        let downloaded = Location::resolve(original, Translocation::None);
        let plan = Plan::Manual("test");
        assert!(downloaded.view(&plan).is_writable);
        set_mode(&downloads, 0o555);
        assert!(!downloaded.view(&plan).is_writable);
        set_mode(&downloads, 0o755);
        let json = serde_json::to_value(location.view(&Plan::Move(destination))).unwrap();
        assert_eq!(
            json.as_object().unwrap().keys().collect::<Vec<_>>(),
            [
                "applications",
                "isTranslocated",
                "isWritable",
                "path",
                "settle"
            ]
        );
        assert_eq!(json["settle"], "move");
        for (kind, name) in [
            (SettleKind::Reopen, "reopen"),
            (SettleKind::Open, "open"),
            (SettleKind::Manual, "manual"),
        ] {
            assert_eq!(serde_json::to_value(kind).unwrap(), name);
        }
    }

    #[test]
    fn the_persons_own_applications_folder_counts_before_it_exists() {
        let home = tempfile::tempdir().unwrap();
        let downloaded = home.path().join("Downloads/Claude Manager.app");
        let own = home.path().join("Applications");
        let canonical = std::fs::canonicalize(home.path()).unwrap();
        assert_eq!(move_destination(&downloaded, &own), None);
        assert_eq!(
            destination_in(&own, &downloaded, true),
            Some(canonical.join("Applications/Claude Manager.app"))
        );
        set_mode(home.path(), 0o555);
        assert_eq!(destination_in(&own, &downloaded, true), None);
        set_mode(home.path(), 0o755);
        std::fs::create_dir(&own).unwrap();
        assert_eq!(
            destination_in(&own, &downloaded, true),
            Some(canonical.join("Applications/Claude Manager.app"))
        );
    }

    #[test]
    fn a_place_that_refuses_changes_names_the_app_and_where_it_could_go() {
        let dir = tempfile::tempdir().unwrap();
        let applications = dir.path().join("Applications");
        std::fs::create_dir_all(&applications).unwrap();
        let bundle = dir.path().join("Volumes/Claude Manager/Claude Manager.app");
        let refused = io::Error::from_raw_os_error(nix::libc::EROFS);
        assert!(refuses_changes(&refused));
        assert!(refuses_changes(&io::Error::from_raw_os_error(
            nix::libc::EACCES
        )));
        assert!(refuses_changes(&io::Error::from_raw_os_error(
            nix::libc::EPERM
        )));
        assert!(!refuses_changes(&io::Error::from_raw_os_error(
            nix::libc::ENOSPC
        )));

        let error = read_only(&bundle, &applications, &refused);
        assert_eq!(error.code, ErrorCode::UpdateLocationReadOnly);
        assert_eq!(error.param("path"), Some(bundle.to_str().unwrap()));
        let destination = std::fs::canonicalize(&applications)
            .unwrap()
            .join("Claude Manager.app");
        assert_eq!(error.param("applications"), destination.to_str());

        set_mode(&applications, 0o555);
        let error = read_only(&bundle, &applications, &refused);
        assert_eq!(error.param("applications"), None);
        set_mode(&applications, 0o755);
    }
}
