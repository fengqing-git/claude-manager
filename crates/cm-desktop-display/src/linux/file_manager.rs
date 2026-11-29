//! `org.freedesktop.FileManager1` on the session bus, so "Show in file manager" shows shared
//! files in this computer's file manager. Electron's `shell.showItemInFolder` asks the portal's
//! `OpenURI.OpenDirectory`, which calls `ShowItems` here (or calls `ShowItems` itself when no
//! portal runs); with nobody owning the name, the portal offered Linux apps for the folder.
//!
//! Each named file or folder goes through the same checks and allowance as `open.sock` and is
//! shown, never opened (`open_path` with `reveal`). Calls are answered at once and as done: a
//! failure would send the portal back to that Linux app chooser.

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};

use cm_desktop_wire::ToHost;
use zbus::interface;

use crate::linux::host::HostLink;
use crate::linux::open_url::{self, Limit};
use crate::url_gate::{self, Rejection};

const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
/// Calls waiting for the checks; more are dropped.
const QUEUE: usize = 4;

struct FileManager {
    calls: SyncSender<Vec<PathBuf>>,
}

#[interface(name = "org.freedesktop.FileManager1", introspection_docs = false)]
impl FileManager {
    fn show_items(&self, uris: Vec<String>, _startup_id: &str) {
        self.take(&uris);
    }

    /// Shown in their parent too, as `xdg-open` shows a folder: opening one on this computer
    /// can start what it holds (an app bundle).
    fn show_folders(&self, uris: Vec<String>, _startup_id: &str) {
        self.take(&uris);
    }

    /// This computer has no properties window for Linux to ask for; the item is shown.
    fn show_item_properties(&self, uris: Vec<String>, _startup_id: &str) {
        self.take(&uris);
    }
}

impl FileManager {
    /// Checks the links here; what touches the disk runs on the worker, off zbus's thread.
    fn take(&self, uris: &[String]) {
        let paths = match url_gate::file_paths(uris) {
            Ok(paths) => paths,
            Err(rejection) => return refuse(rejection),
        };
        let mut valid = Vec::with_capacity(paths.len());
        for path in paths {
            match path {
                Ok(path) => valid.push(path),
                Err(rejection) => refuse(rejection),
            }
        }
        if valid.is_empty() {
            return;
        }
        match self.calls.try_send(valid) {
            Ok(()) | Err(TrySendError::Disconnected(_)) => {}
            Err(TrySendError::Full(_)) => refuse(Rejection::TooOften),
        }
    }
}

/// Owns the name for the session. Without a bus or the name, says so once and the session goes
/// on without it.
pub(crate) fn serve(host: HostLink, limit: Limit) -> Option<zbus::blocking::Connection> {
    let (calls, queue) = mpsc::sync_channel(QUEUE);
    let worker = std::thread::Builder::new()
        .name("file-manager".into())
        .spawn(move || show(&queue, &host, &limit));
    if let Err(error) = worker {
        eprintln!("cm-desktop-display: not serving the file manager: {error}");
        return None;
    }
    let built = zbus::blocking::connection::Builder::session()
        .and_then(|builder| builder.name(NAME))
        .and_then(|builder| builder.serve_at(PATH, FileManager { calls }))
        .and_then(zbus::blocking::connection::Builder::build);
    match built {
        Ok(connection) => Some(connection),
        Err(error) => {
            eprintln!(
                "cm-desktop-display: not serving the file manager: {}",
                reason(&error)
            );
            None
        }
    }
}

/// Until the session drops the service.
fn show(queue: &Receiver<Vec<PathBuf>>, host: &HostLink, limit: &Limit) {
    for path in queue.iter().flatten() {
        let shown =
            open_url::shared(&path).and_then(|shared| open_url::allow(limit).map(|()| shared.path));
        match shown {
            Ok(path) => {
                eprintln!("cm-desktop-display: showing a shared file or folder");
                host.send(&ToHost::OpenPath { path, reveal: true });
            }
            Err(rejection) => refuse(rejection),
        }
    }
}

fn refuse(rejection: Rejection) {
    eprintln!(
        "cm-desktop-display: refused to show in the file manager: {}",
        rejection.reason()
    );
}

/// What went wrong, without the addresses or messages a D-Bus error may carry.
fn reason(error: &zbus::Error) -> String {
    match error {
        zbus::Error::NameTaken => "the name is taken".to_owned(),
        zbus::Error::Address(_) => "no session bus address".to_owned(),
        zbus::Error::InputOutput(error) => format!("I/O error ({:?})", error.kind()),
        zbus::Error::MethodError(name, _, _) => format!("D-Bus error {}", name.as_str()),
        zbus::Error::FDO(error) => format!("D-Bus error {}", zbus::DBusError::name(&**error)),
        _ => "a D-Bus failure".to_owned(),
    }
}
