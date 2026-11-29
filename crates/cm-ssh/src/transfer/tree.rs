//! Folder transfers as tar streams: splitting files into groups for parallel streams, the
//! tar commands, and moving a finished staging folder into place on the machine.

use std::collections::BTreeMap;

use crate::transfer::quote::{path_word, quote};
use crate::transfer::safe_fs::{Entry, Kind};

/// Below this a folder goes as one stream: the extra connections cost more than they save.
pub(crate) const SPLIT_AT: u64 = 16 * 1024 * 1024;
/// Tar streams per connection for a big folder: each channel has its own window (OpenSSH
/// gives 2 MiB), so more streams fill a long link.
pub(crate) const STREAMS_PER_CONNECTION: usize = 4;

/// How many parallel tar streams a folder of `bytes` gets.
pub(crate) fn stream_count(bytes: u64, parallel: usize, connections: usize) -> usize {
    if bytes < SPLIT_AT {
        return 1;
    }
    let parallel = parallel.clamp(1, 4);
    if connections == 0 {
        parallel
    } else {
        parallel.min(connections) * STREAMS_PER_CONNECTION
    }
}

/// Names per `mv` in the move script (well below any argument limit).
const NAMES_PER_MOVE: usize = 256;

/// Splits files into up to `count` groups of similar size, largest first into the lightest
/// group. Folders all go first into group 0 so they exist with their modes.
pub(crate) fn split_groups(entries: Vec<Entry>, count: usize) -> Vec<Vec<Entry>> {
    let count = count.max(1);
    let mut groups: Vec<Vec<Entry>> = vec![Vec::new(); count];
    let mut loads = vec![0u64; count];
    let (mut folders, mut files): (Vec<Entry>, Vec<Entry>) = entries
        .into_iter()
        .partition(|entry| entry.kind == Kind::Dir);
    folders.sort_by(|a, b| a.path.cmp(&b.path));
    groups[0].extend(folders);
    files.sort_by_key(|file| std::cmp::Reverse(file.size));
    for file in files {
        let lightest = (0..count).min_by_key(|&index| loads[index]).unwrap_or(0);
        // Each file also costs a header and a little time of its own.
        loads[lightest] += file.size + 4096;
        groups[lightest].push(file);
    }
    groups.retain(|group| !group.is_empty());
    groups
}

/// Unpacks a tar stream (gzip-compressed with `gzip`) from stdin into `folder`, created
/// first.
pub(crate) fn extract_command(folder: &str, gzip: bool) -> String {
    let folder = path_word(folder);
    let z = if gzip { " -z" } else { "" };
    format!("mkdir -p -- {folder} && tar -x -p --no-same-owner{z} -f - -C {folder}")
}

/// Writes `folder`'s contents as a tar stream; with `listed`, only the NUL-separated names
/// read from stdin (relative to `folder`, not recursing into folders). `COPYFILE_DISABLE`
/// keeps macOS tar from adding `._*` metadata files.
/// With `gzip` the stream is compressed by tar itself, so its exit status covers both.
pub(crate) fn create_command(folder: &str, listed: bool, gzip: bool) -> String {
    let folder = path_word(folder);
    let z = if gzip { " -z" } else { "" };
    if listed {
        format!("env COPYFILE_DISABLE=1 tar -c{z} -f - -C {folder} --no-recursion --null -T -")
    } else {
        format!("env COPYFILE_DISABLE=1 tar -c{z} -f - -C {folder} .")
    }
}

/// NUL-separated names for `create_command(…, true)`.
pub(crate) fn name_list(entries: &[Entry]) -> Vec<u8> {
    let mut list = Vec::new();
    for entry in entries {
        list.extend_from_slice(entry.path.as_bytes());
        list.push(0);
    }
    list
}

/// A script (arguments: staging folder, target folder) that unpacks the tar stream on stdin
/// into the staging folder and then moves `entries` into place, all in one command.
pub(crate) fn extract_and_move_script(entries: &[Entry]) -> String {
    let moves = move_script(entries);
    let rest = moves.strip_prefix(MOVE_PREAMBLE).unwrap_or(&moves);
    format!("{MOVE_PREAMBLE}mkdir -p -- \"$s\"\ntar -x -p --no-same-owner -f - -C \"$s\"\n{rest}")
}

const MOVE_PREAMBLE: &str = "set -e\ns=$1; t=$2\n";

/// A `sh -s` script (arguments: staging folder, target folder) that moves the staged
/// `entries` into the target, replacing files there, then removes the staging folder.
pub(crate) fn move_script(entries: &[Entry]) -> String {
    let mut script = format!("{MOVE_PREAMBLE}mkdir -p -- \"$t\"\ncd -- \"$s\"\n");
    let mut by_folder: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for entry in entries {
        match entry.kind {
            Kind::Dir => {
                by_folder.entry(entry.path.as_str()).or_default();
            }
            Kind::File => {
                let parent = entry.path.rsplit_once('/').map_or("", |(parent, _)| parent);
                by_folder
                    .entry(parent)
                    .or_default()
                    .push(entry.path.as_str());
            }
            Kind::Symlink | Kind::Other => {}
        }
    }
    let folders: Vec<&str> = by_folder
        .keys()
        .copied()
        .filter(|folder| !folder.is_empty())
        .collect();
    for chunk in folders.chunks(NAMES_PER_MOVE) {
        script.push_str("mkdir -p --");
        for folder in chunk {
            script.push_str(" \"$t\"/");
            script.push_str(&quote(folder));
        }
        script.push('\n');
    }
    for (folder, files) in &by_folder {
        let destination = if folder.is_empty() {
            "\"$t\"/".to_owned()
        } else {
            format!("\"$t\"/{}/", quote(folder))
        };
        for chunk in files.chunks(NAMES_PER_MOVE) {
            script.push_str("mv -f --");
            for file in chunk {
                script.push(' ');
                script.push_str(&quote(file));
            }
            script.push(' ');
            script.push_str(&destination);
            script.push('\n');
        }
    }
    script.push_str("cd /\nrm -rf -- \"$s\"\n");
    script
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, kind: Kind, size: u64) -> Entry {
        Entry {
            path: path.to_owned(),
            kind,
            size,
            mtime: 0,
            mode: 0o644,
        }
    }

    #[test]
    fn groups_balance_sizes_and_keep_folders_first() {
        let entries = vec![
            entry("a", Kind::File, 100),
            entry("d", Kind::Dir, 0),
            entry("b", Kind::File, 60),
            entry("c", Kind::File, 50),
        ];
        let groups = split_groups(entries, 2);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0][0].path, "d");
        let sizes: Vec<u64> = groups
            .iter()
            .map(|group| group.iter().map(|entry| entry.size).sum())
            .collect();
        assert_eq!(sizes, [100, 110]);
    }

    #[test]
    fn move_script_moves_files_per_folder() {
        let script = move_script(&[
            entry("d", Kind::Dir, 0),
            entry("d/x y", Kind::File, 1),
            entry("top", Kind::File, 1),
        ]);
        assert!(script.contains("mkdir -p -- \"$t\"/'d'\n"));
        assert!(script.contains("mv -f -- 'd/x y' \"$t\"/'d'/\n"));
        assert!(script.contains("mv -f -- 'top' \"$t\"/\n"));
        assert!(script.ends_with("rm -rf -- \"$s\"\n"));
    }
}
