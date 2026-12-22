//! Links, files and folders the session opens (`xdg-open`, `BROWSER`) come here through
//! `open.sock`: web links go to this computer's account browser as `open_url`, shared files
//! and folders to its default app or file manager as `open_path`.

use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cm_desktop_wire::{MAX_PATH_BYTES, MAX_URL_BYTES, ToHost};

use crate::linux::host::HostLink;
use crate::transfers;
use crate::url_gate::{self, RATE_LIMIT, RATE_WINDOW, RateLimit, Target};

const SOCKET_ENV: &str = "CM_DESKTOP_SOCKET";
const IO_TIMEOUT: Duration = Duration::from_secs(2);

/// `cm-desktop-display open-url <link or path>`: the session decides what it may open.
pub(crate) fn run(url: &str) -> ExitCode {
    if let Err(rejection) = url_gate::classify(url) {
        eprintln!(
            "cm-desktop-display: not opening this: {}",
            rejection.reason()
        );
        return ExitCode::from(1);
    }
    let Some(socket) = std::env::var_os(SOCKET_ENV) else {
        eprintln!("cm-desktop-display: {SOCKET_ENV} is not set");
        return ExitCode::from(1);
    };
    let sent = UnixStream::connect(socket).and_then(|mut stream| {
        stream.set_write_timeout(Some(IO_TIMEOUT))?;
        stream.set_read_timeout(Some(IO_TIMEOUT))?;
        stream.write_all(url.trim().as_bytes())?;
        stream.shutdown(std::net::Shutdown::Write)?;
        let mut answer = [0u8; 1];
        stream.read_exact(&mut answer)?;
        Ok(answer[0])
    });
    match sent {
        Ok(b'1') => ExitCode::SUCCESS,
        Ok(_) => {
            eprintln!("cm-desktop-display: the session refused the link");
            ExitCode::from(1)
        }
        Err(error) => {
            eprintln!("cm-desktop-display: could not reach the session: {error}");
            ExitCode::from(1)
        }
    }
}

/// What Linux may open or show on this computer, `open.sock` and the file manager together.
pub(crate) type Limit = Arc<Mutex<RateLimit>>;

pub(crate) fn limit() -> Limit {
    Arc::new(Mutex::new(RateLimit::new(RATE_WINDOW, RATE_LIMIT)))
}

/// Takes one from the shared allowance.
pub(crate) fn allow(limit: &Limit) -> Result<(), url_gate::Rejection> {
    let mut limit = limit.lock().unwrap_or_else(|poison| poison.into_inner());
    if limit.allow(Instant::now()) {
        Ok(())
    } else {
        Err(url_gate::Rejection::TooOften)
    }
}

/// Serves `open.sock` (0600) on a thread of its own.
pub(crate) fn serve(path: &Path, host: HostLink, limit: Limit) -> std::io::Result<()> {
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    std::thread::Builder::new()
        .name("open-url".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
                    continue;
                };
                handle(stream, &host, &limit);
            }
        })?;
    Ok(())
}

fn handle(mut stream: UnixStream, host: &HostLink, limit: &Limit) {
    let is_same_user = rustix::net::sockopt::socket_peercred(&stream)
        .is_ok_and(|peer| peer.uid == rustix::process::getuid());
    if !is_same_user {
        return;
    }
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let mut bytes = Vec::new();
    let read = (&mut stream)
        .take(MAX_URL_BYTES.max(MAX_PATH_BYTES) as u64 + 1)
        .read_to_end(&mut bytes);
    let verdict = read
        .ok()
        .and_then(|_| String::from_utf8(bytes).ok())
        .ok_or(url_gate::Rejection::NotAUrl)
        .and_then(|text| url_gate::classify(&text))
        .and_then(|target| match target {
            Target::Web(url) => Ok(ToHost::OpenUrl {
                url: url.to_string(),
            }),
            Target::Path(path) => shared(&path).map(|shared| ToHost::OpenPath {
                reveal: shared.is_folder,
                path: shared.path,
            }),
        })
        .and_then(|message| allow(limit).map(|()| message));
    match verdict {
        Ok(message) => {
            match &message {
                ToHost::OpenUrl { url } => {
                    if let Ok(url) = url::Url::parse(url) {
                        eprintln!("cm-desktop-display: opening {}", url_gate::redact(&url));
                    }
                }
                _ => eprintln!("cm-desktop-display: opening a shared file or folder"),
            }
            host.send(&message);
            let _ = stream.write_all(b"1");
        }
        Err(rejection) => {
            eprintln!(
                "cm-desktop-display: refused to open: {}",
                rejection.reason()
            );
            let _ = stream.write_all(b"0");
        }
    }
}

/// A file or folder this computer can open, by the path it has there too.
pub(crate) struct Shared {
    pub path: String,
    /// A folder is only ever shown in the file manager, never opened.
    pub is_folder: bool,
}

/// It exists and, links resolved, lies in a shared folder (the same path on this computer).
pub(crate) fn shared(path: &Path) -> Result<Shared, url_gate::Rejection> {
    let real = path
        .to_str()
        .and_then(|path| transfers::shared_path(path, &mounts()))
        .ok_or(url_gate::Rejection::NotShared)?;
    let is_folder = real.is_dir();
    let path = real
        .into_os_string()
        .into_string()
        .ok()
        .filter(|path| cm_desktop_wire::is_absolute_clean(path))
        .ok_or(url_gate::Rejection::NotShared)?;
    Ok(Shared { path, is_folder })
}

/// The page of a shared file this computer wants opened (`url_gate::file_page`).
pub(crate) fn shared_page(url: &str) -> Result<String, url_gate::Rejection> {
    url_gate::file_page(url, &mounts())
}

fn mounts() -> Vec<PathBuf> {
    std::fs::read_to_string("/proc/self/mountinfo")
        .map(|mountinfo| transfers::shared_mounts(&mountinfo))
        .unwrap_or_default()
}
