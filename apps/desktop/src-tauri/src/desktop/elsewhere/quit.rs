//! Quits an account's desktop app in its Linux (`quit-app.sh`), wherever it is shown: a command
//! run there as a terminal session without a terminal (`terminal.attach`), in a folder shared
//! with the account, as every daemon allows.

use cm_model::{DesktopApp, InstanceId};
use cm_proto::method::{FolderList, FolderWorkspace};
use cm_proto::{
    ApiError, AttachParams, ExitStatus, FolderState, FolderView, InstanceTarget, Program,
    TerminalEnv,
};

use crate::desktop::status::AppKey;
use crate::link::DaemonLink;

const SCRIPT: &str = include_str!("quit-app.sh");
/// What the session is said to come from, as the app's own terminals say.
const ORIGIN: &str = "Claude Manager";
/// `step` of a failure to have a folder to run in, for the main window to say what it was.
const SHARED_FOLDER: &str = "shared_folder";

/// How quitting it went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::desktop) enum Quit {
    /// Its session in Linux ended.
    Ended,
    /// None runs there: still starting, or already over.
    NoneFound,
    /// It runs on after it was asked, and after it was stopped.
    StillThere,
}

pub(in crate::desktop) async fn quit_there(
    link: &DaemonLink,
    key: AppKey,
) -> Result<Quit, ApiError> {
    let cwd = shared_folder(link, key.instance).await?;
    let params = AttachParams {
        instance: key.instance.to_string(),
        program: Program::Shell {
            argv: Some(argv(key.app)),
        },
        cwd,
        tty: None,
        env: TerminalEnv::default(),
        origin: ORIGIN.to_owned(),
        clipboard: false,
        sub_session: false,
    };
    let session = cm_client::attach(link.options(), params).await?;
    outcome(session.wait().await?)
}

fn argv(app: DesktopApp) -> Vec<String> {
    ["/bin/sh", "-c", SCRIPT, "quit-app", app.as_str()]
        .map(str::to_owned)
        .into()
}

fn outcome(status: ExitStatus) -> Result<Quit, ApiError> {
    match status {
        ExitStatus::Code(0) => Ok(Quit::Ended),
        ExitStatus::Code(3) => Ok(Quit::NoneFound),
        ExitStatus::Code(4) => Ok(Quit::StillThere),
        other => Err(ApiError::internal(format!(
            "quitting the desktop app in Linux ended with {}",
            other.shell_code()
        ))),
    }
}

/// Where the command runs: a folder shared with the account, its own first; or its own, which
/// the daemon makes and shares the first time.
async fn shared_folder(link: &DaemonLink, instance: InstanceId) -> Result<String, ApiError> {
    let folders = link.call_typed::<FolderList>(()).await?;
    if let Some(path) = usable(&folders, instance) {
        return Ok(path);
    }
    let own = InstanceTarget {
        instance: instance.to_string(),
    };
    let own = link.call_typed::<FolderWorkspace>(own).await;
    Ok(own.map_err(no_folder)?.path)
}

/// The account's own folder could not be made or shared: its own reasons (a folder error, with
/// its own `reason` too) say why.
fn no_folder(error: ApiError) -> ApiError {
    error.with_param("step", SHARED_FOLDER)
}

fn usable(folders: &[FolderView], instance: InstanceId) -> Option<String> {
    folders
        .iter()
        .filter(|folder| folder.state == FolderState::Ok && folder.instances.contains(&instance))
        .min_by_key(|folder| folder.workspace_of != Some(instance))
        .map(|folder| folder.path.clone())
}

#[cfg(test)]
#[path = "quit_tests.rs"]
mod tests;
