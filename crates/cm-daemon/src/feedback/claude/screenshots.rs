//! Screenshots Claude attaches, read from its Linux. A small program runs there, as the daemon's
//! own exec session: it opens the file without following a link at its end and without waiting
//! on a pipe, takes only a regular file within the size limit, and writes its bytes out. Linux
//! resolves the rest of the path itself, so nothing outside what that Linux already sees can be
//! reached, not even through a shared folder. The bytes are then decoded within limits and
//! written again as plain PNG.

use std::sync::Arc;
use std::time::Duration;

use bytes::BytesMut;

use super::super::images::{self, Accepted, MAX_INPUT_BYTES};
use super::request::shown;
use crate::mcp::{GuestProcess, Launcher, ToGuest};

/// How long reading one file may take.
const READ_LIMIT: Duration = Duration::from_secs(30);
const PYTHON: &str = "/usr/bin/python3";

/// Exits 2 when missing, 3 when not a regular file (a link, a folder, a pipe), 4 when larger
/// than the limit, 5 when it cannot be read.
const READER: &str = r"
import errno, os, stat, sys
path, limit = sys.argv[1], int(sys.argv[2])
flags = os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK | os.O_CLOEXEC | getattr(os, 'O_NOCTTY', 0)
try:
    fd = os.open(path, flags)
except FileNotFoundError:
    sys.exit(2)
except OSError as error:
    sys.exit(3 if error.errno in (errno.ELOOP, errno.EISDIR, errno.ENXIO, errno.ENOTDIR) else 5)
info = os.fstat(fd)
if not stat.S_ISREG(info.st_mode):
    sys.exit(3)
if info.st_size > limit:
    sys.exit(4)
out = sys.stdout.buffer
total = 0
while True:
    chunk = os.read(fd, 65536)
    if not chunk:
        break
    total += len(chunk)
    if total > limit:
        sys.exit(4)
    out.write(chunk)
out.flush()
";

/// A screenshot as it is sent, with a preview for the app.
#[derive(Clone)]
pub(crate) struct Picture {
    pub(crate) png: Vec<u8>,
    pub(crate) preview: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Picture")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.png.len())
            .finish_non_exhaustive()
    }
}

/// Reads and prepares every screenshot at `paths` (absolute Linux paths), in order.
pub(super) async fn prepare(
    launcher: &Arc<dyn Launcher>,
    paths: &[String],
) -> Result<Vec<Picture>, String> {
    let mut pictures = Vec::with_capacity(paths.len());
    for path in paths {
        let bytes = read(launcher.as_ref(), path).await?;
        let prepared = images::prepare_as(bytes, Accepted::Screenshots)
            .await
            .map_err(|_| {
                format!(
                    "{} is not a PNG, JPEG, WebP or GIF picture Claude Manager can read",
                    shown(path)
                )
            })?;
        let png = prepared.png;
        let (png, preview) = tokio::task::spawn_blocking(move || {
            let preview = images::preview(&png);
            (png, preview)
        })
        .await
        .map_err(|_| "a screenshot could not be prepared".to_owned())?;
        let preview = preview.map_err(|_| "a screenshot could not be prepared".to_owned())?;
        pictures.push(Picture {
            png,
            preview,
            width: prepared.width,
            height: prepared.height,
        });
    }
    Ok(pictures)
}

/// The bytes of the file at `path` in Linux.
pub(super) async fn read(launcher: &dyn Launcher, path: &str) -> Result<Vec<u8>, String> {
    let argv = vec![
        PYTHON.to_owned(),
        "-I".to_owned(),
        "-c".to_owned(),
        READER.to_owned(),
        path.to_owned(),
        MAX_INPUT_BYTES.to_string(),
    ];
    let reading = async {
        let GuestProcess {
            input,
            mut output,
            close,
        } = launcher.spawn(argv).await.map_err(|error| {
            tracing::debug!(%error, "could not start reading a screenshot in Linux");
            "the screenshot could not be read in Linux".to_owned()
        })?;
        let _ = input.send(ToGuest::Eof).await;
        let _closing = close.drop_guard();
        let mut bytes = BytesMut::new();
        let mut code = None;
        while let Some(event) = output.recv().await {
            match event {
                cm_ssh::ProcessEvent::Stdout(chunk) => {
                    if (bytes.len() + chunk.len()) as u64 > MAX_INPUT_BYTES {
                        return Err(too_large(path));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                cm_ssh::ProcessEvent::Stderr(_) => {}
                cm_ssh::ProcessEvent::Exit(exit) => {
                    code = Some(exit);
                    break;
                }
            }
        }
        match code {
            Some(cm_ssh::Exit::Code(0)) => Ok(bytes.to_vec()),
            Some(cm_ssh::Exit::Code(2)) => Err(format!("{} does not exist in Linux", shown(path))),
            Some(cm_ssh::Exit::Code(3)) => Err(format!(
                "{} is not a regular file (links, folders and pipes are not read); give the path of the picture itself",
                shown(path)
            )),
            Some(cm_ssh::Exit::Code(4)) => Err(too_large(path)),
            _ => Err(format!("{} could not be read in Linux", shown(path))),
        }
    };
    tokio::time::timeout(READ_LIMIT, reading)
        .await
        .map_err(|_| format!("reading {} in Linux took too long", shown(path)))?
}

fn too_large(path: &str) -> String {
    format!(
        "{} is larger than the {} MB a screenshot may be",
        shown(path),
        MAX_INPUT_BYTES / (1024 * 1024)
    )
}
