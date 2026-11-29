//! The picker page's commands (`capabilities/desktop.json`). Each names the picker it is for;
//! the session refuses unless that picker is open in the calling window, so a page can only
//! act on the request it shows.

use std::time::Duration;

use cm_desktop_wire::{ListingError, is_absolute_clean};
use cm_proto::{ApiError, ErrorCode};
use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, State, Webview};
use tauri_plugin_dialog::DialogExt as _;
use tokio::sync::oneshot;

use super::answer::{self, Answer};
use super::listing::{self, HostListing};
use super::names;
use super::places::{self, Places};
use super::shown;
use crate::desktop::engine::Listing;
use crate::desktop::files::Shares;
use crate::desktop::session::{Command, PickerContext};
use crate::desktop::sessions::{DesktopSessions, Route};
use crate::link::DaemonLink;

/// How long Linux may take to list a folder.
const LINUX_LIST_WAIT: Duration = Duration::from_secs(15);

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LinuxListing {
    path: String,
    parent: Option<String>,
    entries: Vec<String>,
    truncated: bool,
}

#[derive(Debug, Serialize)]
pub(crate) struct MadeFolder {
    path: String,
}

/// The places the picker offers.
#[tauri::command]
pub(crate) async fn desktop_picker_places(
    webview: Webview,
    app: AppHandle,
    link: State<'_, DaemonLink>,
    sessions: State<'_, DesktopSessions>,
    request: u32,
) -> Result<Places, ApiError> {
    let (_, context) = open_picker(&sessions, &webview, request).await?;
    places::places(
        &app,
        &link,
        context.instance,
        context.chooser.current_folder,
        context.chooser.home,
    )
    .await
}

/// The folders inside a folder of this computer.
#[tauri::command]
pub(crate) async fn desktop_picker_list(
    webview: Webview,
    link: State<'_, DaemonLink>,
    sessions: State<'_, DesktopSessions>,
    request: u32,
    path: String,
) -> Result<HostListing, ApiError> {
    let (_, context) = open_picker(&sessions, &webview, request).await?;
    let shares = Shares::of(&link, context.instance).await;
    tokio::task::spawn_blocking(move || listing::list(&path, &shares))
        .await
        .map_err(|_| ApiError::internal("the folder could not be listed"))?
}

/// The folders inside a Linux folder, as Linux lists them.
#[tauri::command]
pub(crate) async fn desktop_picker_linux_list(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    request: u32,
    path: String,
) -> Result<LinuxListing, ApiError> {
    if path != "/" && !is_absolute_clean(&path) {
        return Err(ApiError::invalid_request(
            "a Linux folder must be an absolute path",
        ));
    }
    let route = sessions.route(webview.label())?;
    let (reply, listed) = oneshot::channel();
    route
        .send(Command::PickerLinuxList {
            toplevel: route.toplevel,
            request,
            path,
            reply,
        })
        .await?;
    let listing = match tokio::time::timeout(LINUX_LIST_WAIT, listed).await {
        Ok(Ok(result)) => result?,
        Ok(Err(_)) => return Err(ApiError::not_found("folder picker", request)),
        Err(_) => {
            return Err(ApiError::new(
                ErrorCode::GuestUnreachable,
                "Linux did not list the folder in time",
            ));
        }
    };
    linux_listing(listing)
}

/// Makes a folder of this computer, for the person to choose.
#[tauri::command]
pub(crate) async fn desktop_picker_make_folder(
    webview: Webview,
    sessions: State<'_, DesktopSessions>,
    request: u32,
    parent: String,
    name: String,
) -> Result<MadeFolder, ApiError> {
    open_picker(&sessions, &webview, request).await?;
    let made = tokio::task::spawn_blocking(move || names::make_folder(&parent, &name))
        .await
        .map_err(|_| ApiError::internal("the folder could not be made"))??;
    Ok(MadeFolder { path: shown(&made) })
}

/// The system's own folder dialog, over the picker's window, for places the list lacks.
#[tauri::command]
pub(crate) async fn desktop_picker_browse(
    webview: Webview,
    app: AppHandle,
    sessions: State<'_, DesktopSessions>,
    request: u32,
) -> Result<Option<String>, ApiError> {
    open_picker(&sessions, &webview, request).await?;
    let window = webview.window();
    let dialog = app
        .dialog()
        .file()
        .set_parent(&window)
        .set_can_create_directories(true);
    crate::commands::host::choose(|done| dialog.pick_folder(done)).await
}

/// The person's answer: shares what must be shared, then tells Linux.
#[tauri::command]
pub(crate) async fn desktop_picker_answer(
    webview: Webview,
    link: State<'_, DaemonLink>,
    sessions: State<'_, DesktopSessions>,
    request: u32,
    answer: Value,
) -> Result<(), ApiError> {
    let answer: Answer = serde_json::from_value(answer)
        .map_err(|_| ApiError::invalid_request("the answer is cancel, host or linux"))?;
    let (route, context) = open_picker(&sessions, &webview, request).await?;
    let folders = answer::resolve(&link, context.instance, answer).await?;
    let (reply, done) = oneshot::channel();
    route
        .send(Command::PickerAnswer {
            toplevel: route.toplevel,
            request,
            folders,
            reply,
        })
        .await?;
    done.await.map_err(|_| ApiError::disconnected())?
}

/// The calling window's session, when `request` is the picker open there.
async fn open_picker(
    sessions: &DesktopSessions,
    webview: &Webview,
    request: u32,
) -> Result<(Route, PickerContext), ApiError> {
    let route = sessions.route(webview.label())?;
    let (reply, context) = oneshot::channel();
    route
        .send(Command::PickerContext {
            toplevel: route.toplevel,
            request,
            reply,
        })
        .await?;
    match context.await {
        Ok(Some(context)) => Ok((route, context)),
        _ => Err(ApiError::not_found("folder picker", request)),
    }
}

fn linux_listing(listing: Listing) -> Result<LinuxListing, ApiError> {
    if let Some(error) = listing.error {
        let (code, message) = match error {
            ListingError::Missing => (ErrorCode::FolderMissing, "no such folder in Linux"),
            ListingError::Denied => (ErrorCode::FolderAccessDenied, "Linux refused to list it"),
            ListingError::NotFolder => (ErrorCode::NotADirectory, "not a folder in Linux"),
            ListingError::Closed => (ErrorCode::NotFound, "the folder picker is closed"),
            ListingError::Failed => (ErrorCode::Internal, "Linux could not list the folder"),
        };
        return Err(ApiError::new(code, message));
    }
    let parent = linux_parent(&listing.path);
    Ok(LinuxListing {
        path: listing.path,
        parent,
        entries: listing.entries,
        truncated: listing.truncated,
    })
}

fn linux_parent(path: &str) -> Option<String> {
    if path == "/" {
        return None;
    }
    match path.rsplit_once('/') {
        Some(("", _)) => Some("/".to_owned()),
        Some((parent, _)) => Some(parent.to_owned()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_folders_know_their_parent() {
        assert_eq!(linux_parent("/"), None);
        assert_eq!(linux_parent("/home").as_deref(), Some("/"));
        assert_eq!(linux_parent("/home/ann/專案").as_deref(), Some("/home/ann"));
    }

    #[test]
    fn a_failed_listing_is_an_error_the_page_knows() {
        let failed = |error| Listing {
            path: "/home/ann".into(),
            entries: Vec::new(),
            truncated: false,
            error: Some(error),
        };
        assert_eq!(
            linux_listing(failed(ListingError::Denied))
                .unwrap_err()
                .code,
            ErrorCode::FolderAccessDenied
        );
        assert_eq!(
            linux_listing(failed(ListingError::Missing))
                .unwrap_err()
                .code,
            ErrorCode::FolderMissing
        );
        let listed = linux_listing(Listing {
            path: "/home/ann".into(),
            entries: vec!["a".into()],
            truncated: true,
            error: None,
        })
        .unwrap();
        assert_eq!(listed.parent.as_deref(), Some("/home"));
        assert!(listed.truncated);
    }
}
