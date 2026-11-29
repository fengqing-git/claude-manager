//! Listing a folder tree on the machine: one command (GNU `find -printf`, or `find -exec
//! stat`), or for a server without a shell an SFTP walk with many folders read at once.

use std::sync::atomic::{AtomicUsize, Ordering};

use bytes::Bytes;
use futures::stream::{FuturesUnordered, StreamExt};

use crate::error::Error;
use crate::sftp::{FileAttributes, Sftp};
use crate::transfer::machine::Machine;
use crate::transfer::probe::Tools;
use crate::transfer::quote::{path_word, sftp_path, sh};
use crate::transfer::remote_path::join;
use crate::transfer::safe_fs::{Entry, Kind, MAX_ENTRIES, components};
use crate::transfer::{Shell, pipe};

/// Directories read at once during an SFTP walk.
const WALK_CONCURRENCY: usize = 256;
const MAX_LISTING: usize = 512 * 1024 * 1024;

/// Every entry under `root` (paths relative to it), without following links.
pub(crate) async fn list(
    machine: &Machine<'_>,
    sftp: Option<&Sftp>,
    root: &str,
    tools: &Tools,
) -> Result<Vec<Entry>, Error> {
    // One command beats an SFTP walk, which costs round trips per folder level.
    if tools.shell || sftp.is_none() {
        return by_command(machine.shell, root).await;
    }
    match sftp {
        Some(sftp) => walk(sftp, &sftp_path(root)).await,
        None => Err(Error::unsupported("the machine cannot list folders")),
    }
}

/// GNU `find -printf` where there is one, else `find -exec stat` (GNU or BSD); the first
/// line says which. Through `sh`: the `if` would not parse in every login shell.
const LIST_SCRIPT: &str = r#"cd -- "$1" || exit 1
if find . -maxdepth 0 -printf '' >/dev/null 2>&1; then
  echo gnu; find . -mindepth 1 -printf '%y\t%s\t%T@\t%m\t%P\0'
elif stat -c %s . >/dev/null 2>&1; then
  echo stat; find . ! -name . -exec stat -c '%F	%s	%Y	%a	%n' {} +
else
  echo stat; find . ! -name . -exec stat -f '%HT%t%z%t%m%t%Lp%t%N' {} +
fi"#;

/// The listing in one command, without knowing the machine's tools first.
pub(crate) async fn by_command(shell: &dyn Shell, root: &str) -> Result<Vec<Entry>, Error> {
    let command = sh(LIST_SCRIPT, &[path_word(root)]);
    let output = pipe::run(shell, &command, Bytes::new(), MAX_LISTING).await?;
    match output.iter().position(|&byte| byte == b'\n') {
        Some(end) if &output[..end] == b"gnu" => parse_find(&output[end + 1..]),
        Some(end) if &output[..end] == b"stat" => Ok(parse_stat(&output[end + 1..])),
        _ => Err(Error::invalid_data("unexpected listing output")),
    }
}

fn parse_stat(output: &[u8]) -> Vec<Entry> {
    let text = String::from_utf8_lossy(output);
    let mut entries = Vec::new();
    for line in text.lines() {
        let mut fields = line.splitn(5, '\t');
        let (Some(kind), Some(size), Some(time), Some(mode), Some(path)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            continue;
        };
        let Ok(parts) = components(path) else {
            continue;
        };
        if parts.is_empty() || entries.len() >= MAX_ENTRIES {
            continue;
        }
        let kind = kind.to_ascii_lowercase();
        entries.push(Entry {
            path: parts.join("/"),
            kind: if kind.starts_with("regular") {
                Kind::File
            } else if kind == "directory" {
                Kind::Dir
            } else if kind.starts_with("symbolic") {
                Kind::Symlink
            } else {
                Kind::Other
            },
            size: size.parse().unwrap_or(0),
            mtime: time.parse().unwrap_or(0),
            mode: u32::from_str_radix(mode, 8).unwrap_or(0o644) & 0o7777,
        });
    }
    entries
}

fn parse_find(output: &[u8]) -> Result<Vec<Entry>, Error> {
    let mut entries = Vec::new();
    for record in output.split(|&byte| byte == 0) {
        if record.is_empty() {
            continue;
        }
        let Ok(text) = std::str::from_utf8(record) else {
            tracing::debug!("skipping a remote name that is not UTF-8");
            continue;
        };
        let mut fields = text.splitn(5, '\t');
        let (Some(kind), Some(size), Some(time), Some(mode), Some(path)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return Err(Error::invalid_data("unexpected find output"));
        };
        let Ok(parts) = components(path) else {
            tracing::debug!("skipping a remote name we cannot use");
            continue;
        };
        if parts.is_empty() {
            continue;
        }
        entries.push(Entry {
            path: parts.join("/"),
            kind: match kind {
                "f" => Kind::File,
                "d" => Kind::Dir,
                "l" => Kind::Symlink,
                _ => Kind::Other,
            },
            size: size.parse().unwrap_or(0),
            mtime: time
                .split('.')
                .next()
                .and_then(|seconds| seconds.parse().ok())
                .unwrap_or(0),
            mode: u32::from_str_radix(mode, 8).unwrap_or(0o644) & 0o7777,
        });
        if entries.len() > MAX_ENTRIES {
            return Err(Error::invalid_data(
                "the remote folder has too many entries",
            ));
        }
    }
    Ok(entries)
}

pub(crate) async fn walk(sftp: &Sftp, root: &str) -> Result<Vec<Entry>, Error> {
    let mut entries = Vec::new();
    let mut pending = vec![String::new()];
    let mut reading = FuturesUnordered::new();
    let count = AtomicUsize::new(0);
    loop {
        while reading.len() < WALK_CONCURRENCY {
            let Some(relative) = pending.pop() else { break };
            let full = if relative.is_empty() {
                root.to_owned()
            } else {
                join(root, &relative)
            };
            reading.push(async move { (relative, sftp.read_dir(&full).await) });
        }
        let Some((relative, listing)) = reading.next().await else {
            break;
        };
        for item in listing? {
            if components(&item.name).map_or(true, |parts| parts.len() != 1) {
                continue;
            }
            let path = if relative.is_empty() {
                item.name
            } else {
                format!("{relative}/{}", item.name)
            };
            let entry = entry_from(path, &item.attributes);
            if entry.kind == Kind::Dir {
                pending.push(entry.path.clone());
            }
            entries.push(entry);
            if count.fetch_add(1, Ordering::Relaxed) > MAX_ENTRIES {
                return Err(Error::invalid_data(
                    "the remote folder has too many entries",
                ));
            }
        }
    }
    Ok(entries)
}

fn entry_from(path: String, attributes: &FileAttributes) -> Entry {
    let kind = if attributes.is_dir() {
        Kind::Dir
    } else if attributes.is_file() {
        Kind::File
    } else if attributes.is_symlink() {
        Kind::Symlink
    } else {
        Kind::Other
    };
    Entry {
        path,
        kind,
        size: attributes.size.unwrap_or(0),
        mtime: i64::from(attributes.mtime.unwrap_or(0)),
        mode: attributes.permissions.unwrap_or(0o644) & 0o7777,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_find_records_and_skips_bad_names() {
        let output = b"d\t4096\t1700000000.5\t755\tsub\0f\t12\t1700000001.0000000000\t644\tsub/a b.txt\0f\t1\t1.0\t600\t../evil\0l\t7\t2.0\t777\tlink\0";
        let entries = parse_find(output).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].kind, Kind::Dir);
        assert_eq!(entries[1].path, "sub/a b.txt");
        assert_eq!(
            (entries[1].size, entries[1].mtime, entries[1].mode),
            (12, 1_700_000_001, 0o644)
        );
        assert_eq!(entries[2].kind, Kind::Symlink);
    }

    #[test]
    fn parses_gnu_and_bsd_stat_lines() {
        let entries = parse_stat(
            b"regular file\t5\t1700000000\t644\t./a/b\nDirectory\t64\t1\t755\t./a\nRegular File\t0\t2\t600\t./e\nbad line\n",
        );
        let kinds: Vec<_> = entries
            .iter()
            .map(|entry| (entry.path.as_str(), entry.kind))
            .collect();
        assert_eq!(
            kinds,
            [("a/b", Kind::File), ("a", Kind::Dir), ("e", Kind::File)]
        );
    }

    #[test]
    fn refuses_malformed_find_output() {
        assert!(parse_find(b"garbage\0").is_err());
    }
}
