//! `update.*`: the newest release of the app, its download, and the file the app shell
//! installs (`crate::update`).

use cm_proto::{ApiError, UpdateFile, UpdateStatus};

use crate::daemon::Daemon;

pub(crate) fn status(daemon: &Daemon) -> UpdateStatus {
    daemon.updates.status()
}

pub(crate) async fn check(daemon: &Daemon) -> UpdateStatus {
    daemon.updates.check(true).await
}

pub(crate) fn download(daemon: &Daemon) -> Result<UpdateStatus, ApiError> {
    daemon.updates.download()
}

pub(crate) async fn file(daemon: &Daemon) -> Result<UpdateFile, ApiError> {
    daemon.updates.file().await
}

pub(crate) fn without_patch(daemon: &Daemon) -> Result<UpdateStatus, ApiError> {
    daemon.updates.without_patch()
}
