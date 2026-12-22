//! A file on this computer for an account's Google Chrome (`browser.openFile`), so a page in a
//! shared folder never opens in this computer's own browser. What the caller names is looked up
//! again here, links followed, and the address Google Chrome gets is made from what was found.
//! Linux checks it once more. Paths never reach the log.

use std::path::{Path, PathBuf};

use cm_platform::FolderRules;
use cm_proto::{ApiError, BrowserStatus, FolderState, OpenBrowserFile};
use url::Url;

use crate::daemon::Daemon;
use crate::errors::api;
use crate::mcp::is_within;
use crate::views::folder_views;

pub(crate) async fn open(
    daemon: &Daemon,
    request: OpenBrowserFile,
) -> Result<BrowserStatus, ApiError> {
    let id = request.instance;
    let (instance, folders) = daemon
        .store
        .call(move |store| Ok((store.instance(id)?, store.list_folders()?)))
        .await?;
    let instance = instance.ok_or_else(|| ApiError::not_found("account", id))?;
    daemon.auth.permit(&instance)?;
    let shared: Vec<PathBuf> = folder_views(daemon, folders)
        .await?
        .into_iter()
        .filter(|folder| folder.state == FolderState::Ok)
        .filter(|folder| folder.instances.contains(&id) || folder.workspace_of == Some(id))
        .map(|folder| PathBuf::from(folder.path))
        .collect();
    let rules = daemon.folder_rules();
    let page = tokio::task::spawn_blocking(move || page(Path::new(&request.path), &shared, &rules))
        .await
        .map_err(api)?
        .ok_or_else(|| ApiError::invalid_request("not a file in a folder this account sees"))?;
    daemon.guest_browser.show(id, Some(&page));
    Ok(BrowserStatus::stopped(id))
}

/// Where Linux sees the file at `path`, as an address: only a regular file that, links followed,
/// is inside one of the `shared` folders and not in one Linux is kept from. Blocking.
fn page(path: &Path, shared: &[PathBuf], rules: &FolderRules) -> Option<Url> {
    if !path.is_absolute() {
        return None;
    }
    let file = std::fs::canonicalize(path).ok()?;
    let is_seen = shared.iter().any(|folder| is_within(&file, folder))
        && rules.protected_holding(&file).is_none();
    if !is_seen || !file.is_file() {
        return None;
    }
    let linux = cm_model::guest_path(&file)?;
    let mut url = Url::parse("file:///").ok()?;
    url.path_segments_mut()
        .ok()?
        .clear()
        .extend(linux.split('/').skip(1));
    cm_desktop_wire::is_file_link(url.as_str()).then_some(url)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    fn rules(own: Option<PathBuf>) -> FolderRules {
        FolderRules::new(PathBuf::new(), own)
    }

    #[test]
    fn gives_the_real_place_of_a_file_the_account_sees() {
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().canonicalize().unwrap();
        fs::create_dir(shared.join("docs")).unwrap();
        let file = shared.join("docs/報告 100% #1?.html");
        fs::write(&file, b"x").unwrap();
        symlink(&file, shared.join("latest.html")).unwrap();
        let address = format!(
            "file://{}/docs/%E5%A0%B1%E5%91%8A%20100%25%20%231%3F.html",
            shared.display()
        );
        for path in [
            file,
            shared.join("latest.html"),
            shared.join("docs/../latest.html"),
        ] {
            let page = page(&path, std::slice::from_ref(&shared), &rules(None));
            assert_eq!(page.unwrap().as_str(), address, "{}", path.display());
        }
    }

    #[test]
    fn refuses_whatever_is_not_a_file_the_account_sees() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let (shared, own) = (root.join("shared"), root.join("shared/own"));
        fs::create_dir_all(&own).unwrap();
        fs::create_dir(root.join("shared-too")).unwrap();
        for name in ["private.html", "shared-too/a.html", "shared/a.html"] {
            fs::write(root.join(name), b"x").unwrap();
        }
        fs::write(own.join("a.html"), b"x").unwrap();
        symlink(root.join("private.html"), shared.join("out.html")).unwrap();
        symlink(&root, shared.join("up")).unwrap();
        let (folders, rules) = ([shared.clone()], rules(Some(own.clone())));
        assert!(page(&shared.join("a.html"), &folders, &rules).is_some());
        for (path, why) in [
            (root.join("private.html"), "outside the shared folders"),
            (root.join("shared-too/a.html"), "a folder named alike"),
            (shared.join("out.html"), "a link that leads out"),
            (shared.join("up/private.html"), "through such a link"),
            (shared.join("../private.html"), "dots that lead out"),
            (shared.join("gone.html"), "missing"),
            (shared.clone(), "a folder"),
            (own.join("a.html"), "Claude Manager's own folder"),
            (PathBuf::from("a.html"), "relative"),
            (PathBuf::from("file:///etc/hosts"), "an address"),
        ] {
            assert_eq!(page(&path, &folders, &rules), None, "{why}");
        }
        assert_eq!(page(&shared.join("a.html"), &[], &rules), None);
    }
}
