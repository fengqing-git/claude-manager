//! `logs.tail`: the last lines of the newest log file, then (when following) new lines as they
//! are written.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bytes::Bytes;
use cm_platform::ipc::Stream as IpcStream;
use cm_proto::{
    ApiError, ExitStatus, Frame, FrameCodec, MAX_TAIL_LINES, Notice, NoticeCode, Response,
    StreamEvent, TailLogs, Tailing,
};
use futures::{SinkExt, StreamExt};
use tokio::sync::broadcast::error::RecvError;
use tokio_util::codec::Framed;

use super::send;
use crate::daemon::Daemon;
use crate::errors::{Chain, api};

/// How far back from the end of the log file to look for lines.
const MAX_TAIL_BYTES: u64 = 4 * 1024 * 1024;

pub(super) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    id: u32,
    params: TailLogs,
) {
    let (mut sink, mut frames) = framed.split();
    if params.lines > MAX_TAIL_LINES {
        let error =
            ApiError::invalid_request("too many lines requested").with_param("max", MAX_TAIL_LINES);
        let _ = send(&mut sink, &Response::new(id, Err(error))).await;
        return;
    }
    // Subscribe before reading the file so no line falls in between.
    let mut live = params.follow.then(|| daemon.logs.subscribe());
    let accepted = serde_json::to_value(Tailing {}).map_err(api);
    if send(&mut sink, &Response::new(id, accepted)).await.is_err() {
        return;
    }
    let dir = daemon.paths.log_dir().to_owned();
    let lines = params.lines;
    let history = tokio::task::spawn_blocking(move || read_tail(&dir, lines)).await;
    match history {
        Ok(Ok(history)) if !history.is_empty() => {
            if sink.send(Frame::Data(history)).await.is_err() {
                return;
            }
        }
        Ok(Ok(_)) => {}
        Ok(Err(error)) => tracing::warn!(error = %Chain(&error), "could not read the log"),
        Err(error) => tracing::warn!(error = %Chain(&error), "could not read the log"),
    }
    let Some(live) = live.as_mut() else {
        let _ = send(&mut sink, &StreamEvent::Exit(ExitStatus::Code(0))).await;
        return;
    };
    loop {
        tokio::select! {
            () = daemon.closing.cancelled() => {
                let notice = Notice::new(NoticeCode::DaemonStopping, None);
                let _ = send(&mut sink, &StreamEvent::Notice(notice)).await;
                let _ = send(&mut sink, &StreamEvent::Exit(ExitStatus::Code(0))).await;
                return;
            }
            chunk = live.recv() => {
                let data = match chunk {
                    Ok(chunk) => chunk,
                    Err(RecvError::Lagged(skipped)) => {
                        Bytes::from(format!("... {skipped} log entries skipped ...\n"))
                    }
                    Err(RecvError::Closed) => return,
                };
                if sink.send(Frame::Data(data)).await.is_err() {
                    return;
                }
            }
            frame = frames.next() => match frame {
                Some(Ok(Frame::Control(_) | Frame::Data(_) | Frame::Stderr(_))) => {}
                Some(Err(_)) | None => return,
            },
        }
    }
}

/// The last `lines` lines of the newest daemon log file.
fn read_tail(dir: &Path, lines: u32) -> io::Result<Bytes> {
    let Some(newest) = newest_log(dir)? else {
        return Ok(Bytes::new());
    };
    let mut file = File::open(newest)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(MAX_TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut text = Vec::new();
    file.read_to_end(&mut text)?;
    if start > 0 {
        // Drop the partial line at the cut.
        let first_break = text
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(text.len(), |i| i + 1);
        text.drain(..first_break);
    }
    Ok(Bytes::from(last_lines(text, lines as usize)))
}

fn last_lines(mut text: Vec<u8>, lines: usize) -> Vec<u8> {
    if lines == 0 {
        return Vec::new();
    }
    let body = text.strip_suffix(b"\n").map_or(text.len(), <[u8]>::len);
    let cut = text[..body]
        .iter()
        .enumerate()
        .rev()
        .filter(|&(_, &byte)| byte == b'\n')
        .nth(lines - 1)
        .map_or(0, |(index, _)| index + 1);
    text.drain(..cut);
    text
}

fn newest_log(dir: &Path) -> io::Result<Option<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // Daily file names sort by date.
    Ok(entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("daemon.") && name.ends_with(".log"))
        })
        .max())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_lines() {
        let text = b"one\ntwo\nthree\n".to_vec();
        assert_eq!(last_lines(text.clone(), 2), b"two\nthree\n");
        assert_eq!(last_lines(text.clone(), 5), b"one\ntwo\nthree\n");
        assert_eq!(last_lines(text, 0), b"");
        assert_eq!(last_lines(b"partial".to_vec(), 1), b"partial");
    }

    #[test]
    fn reads_the_newest_file() {
        let dir = tempfile::TempDir::new().unwrap();
        std::fs::write(dir.path().join("daemon.2026-01-01.log"), "old\n").unwrap();
        std::fs::write(dir.path().join("daemon.2026-01-02.log"), "a\nb\nc\n").unwrap();
        std::fs::write(dir.path().join("other.log"), "x\n").unwrap();
        assert_eq!(&read_tail(dir.path(), 2).unwrap()[..], b"b\nc\n");
        assert!(
            read_tail(&dir.path().join("missing"), 2)
                .unwrap()
                .is_empty()
        );
    }
}
