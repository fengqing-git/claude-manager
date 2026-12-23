//! Opening a file or folder that a conversation names in this computer's editor. The page sends
//! an account and a Linux path; the shell turns it into the host path, asks the daemon itself
//! which folders that account sees, and opens the real location only when it lies inside one
//! of them. It always opens an editor or the file manager, never the file's own app, so a
//! script or an app in a shared folder never runs. A picture may be read for the app's own
//! viewer instead ([`picture`]).

mod launch;
#[cfg(target_os = "macos")]
mod macos;
pub(crate) mod picture;
mod target;
mod vscode;
#[cfg(windows)]
mod windows;

use std::path::{Path, PathBuf};

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, FolderState, FolderView, method};
use tauri::{State, Webview};

use self::launch::Action;
use self::target::Refusal;
use crate::commands::daemon::check_main;
use crate::commands::host::MAX_PATH_BYTES;
use crate::error::ShellError;
use crate::link::DaemonLink;

const MAX_LINE: u32 = 10_000_000;
/// The hyphenated form, the only one the interface sends.
const INSTANCE_ID_LENGTH: usize = 36;

#[tauri::command]
pub(crate) async fn open_in_editor(
    webview: Webview,
    link: State<'_, DaemonLink>,
    instance: String,
    path: String,
    line: Option<u32>,
    within: Option<Vec<String>>,
) -> Result<(), ApiError> {
    check_main(&webview)?;
    let request = Request::parse(&instance, &path, line)?;
    let folders = link.call_typed::<method::FolderList>(()).await?;
    let roots = shared_roots(&folders, request.instance);
    tokio::task::spawn_blocking(move || {
        if let Some(within) = &within {
            check_within(&request.path, within)?;
        }
        open(&request, &roots)
    })
    .await
    .map_err(ShellError::from)?
}

struct Request {
    instance: InstanceId,
    /// The host path the Linux path stands for, links not yet resolved.
    path: PathBuf,
    line: Option<u32>,
}

impl Request {
    fn parse(instance: &str, path: &str, line: Option<u32>) -> Result<Self, ApiError> {
        let instance = Some(instance)
            .filter(|text| text.len() == INSTANCE_ID_LENGTH)
            .and_then(|text| text.parse::<InstanceId>().ok())
            .ok_or_else(|| ApiError::invalid_request("the account id is not valid"))?;
        if path.len() > MAX_PATH_BYTES {
            return Err(ApiError::invalid_request("the path is too long"));
        }
        let path = match cm_model::host_path(path) {
            Some(path) => path,
            // On Windows only `/mnt/cm-host/…` leads out of Linux: anything else is its own.
            None if is_plain_linux_path(path) => return Err(not_shared()),
            None => return Err(ApiError::invalid_request("the path is not a plain path")),
        };
        if line.is_some_and(|line| !(1..=MAX_LINE).contains(&line)) {
            return Err(ApiError::invalid_request("the line number is out of range"));
        }
        Ok(Self {
            instance,
            path,
            line,
        })
    }
}

/// An absolute Linux path without `.`, `..`, empty parts or control characters.
fn is_plain_linux_path(path: &str) -> bool {
    path.strip_prefix('/').is_some_and(|rest| {
        rest.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.chars().any(char::is_control)
        })
    })
}

fn not_shared() -> ApiError {
    ApiError::new(
        ErrorCode::FolderNotShared,
        "the path is not in a folder shared with this account",
    )
}

/// The folders `instance` sees right now, as the daemon reports them.
/// Windows records them as `\\?\C:\…`, the way Linux never names them.
fn shared_roots(folders: &[FolderView], instance: InstanceId) -> Vec<PathBuf> {
    folders
        .iter()
        .filter(|folder| folder.state == FolderState::Ok && folder.instances.contains(&instance))
        .map(|folder| cm_platform::without_verbatim_prefix(Path::new(&folder.path)))
        .collect()
}

/// Refuses `path` unless it is really inside one of `folders`, every link followed, answering
/// as for a folder that is not shared. Blocking.
pub(crate) fn check_within(path: &Path, folders: &[String]) -> Result<(), ApiError> {
    let roots: Vec<PathBuf> = folders
        .iter()
        .map(|folder| cm_platform::without_verbatim_prefix(Path::new(folder)))
        .filter(|folder| folder.is_absolute())
        .collect();
    target::resolve(&cm_platform::without_verbatim_prefix(path), &roots)
        .map(drop)
        .map_err(refused)
}

/// Blocking: looks at the disk and starts a program.
fn open(request: &Request, roots: &[PathBuf]) -> Result<(), ApiError> {
    let target = target::resolve(&request.path, roots).map_err(refused)?;
    let action = Action::choose(&target, request.line, launch::has_vscode());
    launch::run(&action)?;
    tracing::debug!(with = action.label(), "opened a path from a conversation");
    Ok(())
}

/// None of these name the path: the log and the page get the code only. A folder the account
/// shares is the one exception, so the access hint can say which folder to allow.
fn refused(refusal: Refusal) -> ApiError {
    match refusal {
        Refusal::NotShared => not_shared(),
        Refusal::Missing => ApiError::new(ErrorCode::NotFound, "nothing exists at the path"),
        Refusal::NotFileOrFolder => {
            ApiError::invalid_request("only files and folders can be opened")
        }
        Refusal::AccessDenied { folder } => ApiError::new(
            ErrorCode::FolderAccessDenied,
            "the shared folder could not be read",
        )
        .with_param("path", folder.display()),
        Refusal::Unreadable(source) => ShellError::Inspect { source }.into(),
    }
}

#[cfg(test)]
mod tests {
    use cm_model::FolderId;
    use pretty_assertions::assert_eq;

    use super::*;

    const ACCOUNT: &str = "0190a5b2-7c3d-7e4f-8a1b-2c3d4e5f6a7b";
    /// A Linux path this computer can see.
    #[cfg(not(windows))]
    const PLAIN: &str = "/a";
    #[cfg(windows)]
    const PLAIN: &str = "/mnt/cm-host/c/a";

    fn folder(path: &str, instances: Vec<InstanceId>, state: FolderState) -> FolderView {
        FolderView {
            id: FolderId::generate(),
            path: path.to_owned(),
            instances,
            read_only: Vec::new(),
            state,
            created_at: jiff::Timestamp::UNIX_EPOCH,
            workspace_of: None,
            shared_for_tasks: Vec::new(),
            issue: None,
        }
    }

    fn code(outcome: Result<Request, ApiError>) -> ErrorCode {
        outcome
            .err()
            .map_or(ErrorCode::Internal, |error| error.code)
    }

    #[test]
    fn accepts_hyphenated_account_ids_only() {
        let account: InstanceId = ACCOUNT.parse().unwrap();
        assert_eq!(
            Request::parse(ACCOUNT, PLAIN, None).unwrap().instance,
            account
        );
        for bad in [
            "",
            "work",
            "0190a5b27c3d7e4f8a1b2c3d4e5f6a7b",
            "{0190a5b2-7c3d-7e4f-8a1b-2c3d4e5f6a7b}",
            "urn:uuid:0190a5b2-7c3d-7e4f-8a1b-2c3d4e5f6a7b",
            "0190a5b2-7c3d-7e4f-8a1b-2c3d4e5f6a7z",
        ] {
            assert_eq!(
                code(Request::parse(bad, PLAIN, None)),
                ErrorCode::InvalidRequest
            );
        }
    }

    #[test]
    fn line_numbers_start_at_one_and_have_a_limit() {
        for line in [None, Some(1), Some(MAX_LINE)] {
            assert_eq!(Request::parse(ACCOUNT, PLAIN, line).unwrap().line, line);
        }
        for line in [Some(0), Some(MAX_LINE + 1), Some(u32::MAX)] {
            assert_eq!(
                code(Request::parse(ACCOUNT, PLAIN, line)),
                ErrorCode::InvalidRequest
            );
        }
    }

    #[test]
    fn refuses_paths_that_are_not_plain() {
        for bad in [
            "",
            "relative/file.md",
            "/a/../b",
            "/mnt/cm-host/c/a/../b",
            "/Users/me/shared/..",
            "/a/./b",
            "/a//b",
            "/a\0b",
            "/a\nb",
        ] {
            assert_eq!(
                code(Request::parse(ACCOUNT, bad, None)),
                ErrorCode::InvalidRequest,
                "{bad:?}"
            );
        }
        let long = format!("/{}", "a".repeat(MAX_PATH_BYTES));
        assert_eq!(
            code(Request::parse(ACCOUNT, &long, None)),
            ErrorCode::InvalidRequest
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn mac_paths_are_the_same_inside_linux() {
        let request = Request::parse(ACCOUNT, "/Users/me/my project/a.md", Some(3)).unwrap();
        assert_eq!(request.path, PathBuf::from("/Users/me/my project/a.md"));
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_come_from_the_host_mount() {
        let request = Request::parse(ACCOUNT, "/mnt/cm-host/c/Users/Me/a.md", None).unwrap();
        assert_eq!(request.path, PathBuf::from(r"C:\Users\Me\a.md"));
        // Linux's own files: not in any shared folder, the same answer as on the Mac.
        let refused = Request::parse(ACCOUNT, "/home/claude/a.md", None);
        assert_eq!(code(refused), ErrorCode::FolderNotShared);
    }

    #[test]
    fn only_folders_the_account_sees_and_that_are_fine_count() {
        let account: InstanceId = ACCOUNT.parse().unwrap();
        let other = InstanceId::generate();
        let folders = [
            folder("/shared/mine", vec![account], FolderState::Ok),
            folder("/shared/both", vec![other, account], FolderState::Ok),
            folder("/shared/theirs", vec![other], FolderState::Ok),
            folder("/shared/gone", vec![account], FolderState::Missing),
            folder("/shared/moved", vec![account], FolderState::Changed),
            folder("/shared/denied", vec![account], FolderState::Inaccessible),
        ];
        assert_eq!(
            shared_roots(&folders, account),
            [PathBuf::from("/shared/mine"), PathBuf::from("/shared/both")]
        );
        assert_eq!(shared_roots(&folders, other).len(), 2);
    }

    #[test]
    fn windows_folders_lose_their_verbatim_prefix() {
        let account: InstanceId = ACCOUNT.parse().unwrap();
        let folders = [folder(
            r"\\?\C:\Users\Me\proj",
            vec![account],
            FolderState::Ok,
        )];
        assert_eq!(
            shared_roots(&folders, account),
            [PathBuf::from(r"C:\Users\Me\proj")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn what_a_member_names_stays_inside_its_project_links_followed() {
        let disk = tempfile::tempdir().unwrap();
        let (project, outside) = (disk.path().join("project"), disk.path().join("outside"));
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(project.join("a.md"), "a").unwrap();
        std::fs::write(outside.join("key"), "k").unwrap();
        std::os::unix::fs::symlink(outside.join("key"), project.join("notes.md")).unwrap();
        std::os::unix::fs::symlink(&outside, project.join("docs")).unwrap();
        let folders = [project.display().to_string()];
        let check = |path: PathBuf| check_within(&path, &folders).map_err(|error| error.code);
        assert_eq!(check(project.join("a.md")), Ok(()));
        assert_eq!(check(project.clone()), Ok(()));
        for path in [
            outside.join("key"),
            project.join("notes.md"),
            project.join("docs/key"),
            project.join("../outside/key"),
        ] {
            assert_eq!(check(path), Err(ErrorCode::FolderNotShared));
        }
        assert_eq!(check(project.join("gone.md")), Err(ErrorCode::NotFound));
        assert_eq!(
            check_within(&project, &[]).map_err(|error| error.code),
            Err(ErrorCode::FolderNotShared)
        );
    }

    #[test]
    fn refusals_never_name_the_path() {
        let folder = PathBuf::from("/Users/me/shared");
        for refusal in [
            Refusal::NotShared,
            Refusal::Missing,
            Refusal::NotFileOrFolder,
            Refusal::Unreadable(std::io::Error::other("disk on fire")),
        ] {
            let error = refused(refusal);
            assert!(error.params.is_empty(), "{error:?}");
            assert!(!error.message.contains('/'), "{error:?}");
        }
        assert_eq!(refused(Refusal::NotShared).code, ErrorCode::FolderNotShared);
        assert_eq!(refused(Refusal::Missing).code, ErrorCode::NotFound);
        let denied = refused(Refusal::AccessDenied { folder });
        assert_eq!(denied.code, ErrorCode::FolderAccessDenied);
        assert_eq!(denied.param("path"), Some("/Users/me/shared"));
        assert!(!denied.message.contains('/'));
    }
}
