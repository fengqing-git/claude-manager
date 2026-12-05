//! Files a person attaches to a chat message, written into the account's Linux under
//! `~/.cache/cm/attachments`, each in a folder of its own, for the message to name by its path.
//!
//! A shell script runs as the user over the account's SSH connection with the file's bytes on its
//! stdin, so what it creates belongs to the user: folders 0700, the file 0600, never over a
//! folder already there, and the file takes its name only once whole. The same script removes
//! attachment folders older than [`KEPT_DAYS`] days, and then writes the file only if the disk
//! has [`space_needed`] free. Nothing here logs a name or a byte.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{ExitStatus, RunOpts, quote};

use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// Where the folders are, below the user's home.
pub const FOLDER: &str = ".cache/cm/attachments";
/// Attachment folders older than this go when another file arrives.
const KEPT_DAYS: u32 = 30;
/// What Linux's disk is to keep free beside an attached file.
const SPARE_BYTES: u64 = 512 * 1024 * 1024;
/// The script's exit code when the disk has too little free.
const NO_SPACE: u32 = 3;
const TIMEOUT: Duration = Duration::from_secs(120);
const MAX_OUTPUT: usize = 8 * 1024;
const MAX_HOME_LEN: usize = 1024;
const ACTION: &str = "saving an attached file";

/// The free bytes Linux's disk needs to take an attached file of `length` bytes.
pub fn space_needed(length: usize) -> u64 {
    (length as u64).saturating_add(SPARE_BYTES)
}

/// Writes `content` to `~/.cache/cm/attachments/<folder>/<name>` and answers that path. Runs to
/// the end even if the caller gives up.
pub(crate) async fn save(
    inner: &Arc<Inner>,
    folder: &str,
    name: &str,
    content: Bytes,
) -> Result<String> {
    let script = script(folder, name, content.len())?;
    let needed = space_needed(content.len());
    let path_in_home = format!("{FOLDER}/{folder}/{name}");
    let client = inner.ready_machine()?.connected_client().await?;
    let hold = inner.activity.hold();
    tokio::spawn(async move {
        let _hold = hold;
        let options = RunOpts {
            timeout: TIMEOUT,
            max_output: MAX_OUTPUT,
            ..RunOpts::default()
        };
        let output = client.run_with_input(&script, content, options).await?;
        if output.status == ExitStatus::Code(NO_SPACE) {
            return Err(InstanceError::NotEnoughLinuxDisk {
                available: free_bytes(&output.stdout)?,
                needed,
            });
        }
        if !output.status.is_success() || output.truncated {
            return Err(InstanceError::GuestCommand {
                action: ACTION,
                detail: cm_guest::excerpt(&output.stderr_text()),
            });
        }
        let home = home_from(&output.stdout)?;
        Ok(format!("{}/{path_in_home}", home.trim_end_matches('/')))
    })
    .await
    .map_err(InstanceError::join(ACTION))?
}

/// The script that writes the `length` bytes on its stdin and then prints `$HOME`. Until the
/// whole file is there it goes by `.part`, a name no attached file can have.
///
/// With less than [`space_needed`] free it writes nothing, prints the free KiB and exits with
/// [`NO_SPACE`]. It reads its input to the end first: unread, it could keep the sender waiting.
fn script(folder: &str, name: &str, length: usize) -> Result<String> {
    // The caller makes both; this keeps a mistake of its from reaching outside the folder.
    for part in [folder, name] {
        if part.starts_with('.') || part.is_empty() || part.contains(['/', '\0']) {
            return Err(failed("not a plain file name"));
        }
    }
    let (folder, name) = (quote(folder), quote(name));
    let needed_kib = space_needed(length).div_ceil(1024);
    Ok(format!(
        r#"set -eu
umask 077
case ${{HOME-}} in /*) ;; *) echo 'no home folder' >&2; exit 1 ;; esac
cache=$HOME/.cache/cm
base=$HOME/{FOLDER}
for dir in "$cache" "$base"; do
  if [ -L "$dir" ]; then echo 'the attachments folder is a link' >&2; exit 1; fi
done
mkdir -p "$base"
chmod 700 "$cache" "$base"
find "$base" -mindepth 1 -maxdepth 1 -type d -mtime +{KEPT_DAYS} -exec rm -rf {{}} + >/dev/null 2>&1 || :
free=$(df -Pk "$base" | awk 'NR == 2 {{ print $4 }}')
case $free in ''|*[!0-9]*) echo 'the free space is unknown' >&2; exit 1 ;; esac
if [ "$free" -lt {needed_kib} ]; then cat >/dev/null; printf '%s\n' "$free"; exit {NO_SPACE}; fi
folder=$base/{folder}
mkdir "$folder"
trap 'rm -rf "$folder"' EXIT
cat >"$folder/.part"
if [ "$(($(wc -c <"$folder/.part")))" -ne {length} ]; then echo 'the file arrived incomplete' >&2; exit 1; fi
mv "$folder/.part" "$folder"/{name} 2>/dev/null || {{ echo 'the file could not be named' >&2; exit 1; }}
trap - EXIT
printf '%s\n' "$HOME"
"#
    ))
}

/// The free bytes, from the KiB the script printed when they were too few.
fn free_bytes(stdout: &[u8]) -> Result<u64> {
    std::str::from_utf8(stdout)
        .ok()
        .and_then(|line| line.trim_end().parse::<u64>().ok())
        .map(|kib| kib.saturating_mul(1024))
        .ok_or_else(|| failed("unexpected answer from Linux"))
}

/// The home folder Linux reported, plain enough to follow `@` in a message: an absolute path of
/// printable ASCII without quotes or `..`, as every home Claude Manager makes is.
fn home_from(stdout: &[u8]) -> Result<&str> {
    stdout
        .strip_suffix(b"\n")
        .and_then(|line| std::str::from_utf8(line).ok())
        .filter(|home| {
            home.starts_with('/')
                && home.len() <= MAX_HOME_LEN
                && home
                    .bytes()
                    .all(|byte| byte.is_ascii_graphic() && byte != b'"')
                && !home.split('/').any(|part| part == "..")
        })
        .ok_or_else(|| failed("unexpected answer from Linux"))
}

fn failed(detail: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action: ACTION,
        detail: detail.to_owned(),
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
#[allow(clippy::disallowed_methods)] // Our own script against a scratch home folder.
mod tests {
    use std::fs;
    use std::io::Write as _;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;
    use std::process::{Command, Output, Stdio};
    use std::time::SystemTime;

    use super::*;

    const DAY: Duration = Duration::from_secs(24 * 60 * 60);

    /// The script as Linux runs it, `sh -c` with the file on stdin, in `home`.
    fn run(home: &Path, script: &str, input: &[u8]) -> Output {
        run_taking(home, script, input).0
    }

    /// [`run`], and whether all of the input was taken.
    fn run_taking(home: &Path, script: &str, input: &[u8]) -> (Output, bool) {
        let mut child = Command::new("/bin/sh")
            .args(["-c", script])
            .env("HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A script that gives up early leaves its input unread.
        let is_taken = child.stdin.take().unwrap().write_all(input).is_ok();
        (child.wait_with_output().unwrap(), is_taken)
    }

    /// `script` on a disk whose `df` reports `free` as its free KiB, whatever this one has.
    fn with_free(free: &str, script: &str) -> String {
        format!(
            r#"df() {{
  [ "$*" = "-Pk $HOME/{FOLDER}" ] || return 1
  printf '%s\n' 'Filesystem 1024-blocks Used Available Capacity Mounted on' '/dev/vda1 9 9 {free} 99% /'
}}
{script}"#
        )
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn age(path: &Path, days: u32) {
        let then = SystemTime::now() - DAY * days;
        fs::File::open(path).unwrap().set_modified(then).unwrap();
    }

    #[test]
    fn writes_the_file_privately_and_says_where_home_is() {
        let home = tempfile::tempdir().unwrap();
        let content: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
        let script = script("a1", "報告 'v2'; $(touch pwned).pdf", content.len()).unwrap();
        let output = run(home.path(), &script, &content);
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            home_from(&output.stdout).unwrap(),
            home.path().to_str().unwrap()
        );

        let folder = home.path().join(FOLDER).join("a1");
        let file = folder.join("報告 'v2'; $(touch pwned).pdf");
        assert_eq!(fs::read(&file).unwrap(), content);
        assert_eq!(mode(&file), 0o600);
        for private in [
            folder.as_path(),
            &home.path().join(FOLDER),
            &home.path().join(".cache/cm"),
        ] {
            assert_eq!(mode(private), 0o700, "{}", private.display());
        }
        let names: Vec<_> = fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "nothing else, no .part: {names:?}");
        assert!(!home.path().join("pwned").exists());
        assert!(!folder.join("pwned").exists());
    }

    #[test]
    fn never_writes_over_what_is_there() {
        let home = tempfile::tempdir().unwrap();
        let first = script("a1", "a.txt", 3).unwrap();
        assert!(run(home.path(), &first, b"one").status.success());
        let again = run(home.path(), &first, b"two");
        assert!(!again.status.success());
        let kept = home.path().join(FOLDER).join("a1/a.txt");
        assert_eq!(fs::read(kept).unwrap(), b"one");
    }

    #[test]
    fn a_file_cut_short_leaves_nothing() {
        let home = tempfile::tempdir().unwrap();
        let script = script("a1", "a.txt", 10).unwrap();
        let output = run(home.path(), &script, b"half");
        assert!(!output.status.success());
        assert!(!home.path().join(FOLDER).join("a1").exists());

        let empty = self::script("a2", "empty", 0).unwrap();
        assert!(run(home.path(), &empty, b"").status.success());
        assert_eq!(
            fs::read(home.path().join(FOLDER).join("a2/empty")).unwrap(),
            b""
        );
    }

    #[test]
    fn takes_a_file_that_leaves_just_enough_room() {
        assert_eq!(space_needed(1 << 20), 513 << 20);
        // The file and the spare exactly, and a byte that needs the whole next KiB.
        for (length, free) in [(1 << 20, 513 << 10), (1, (512 << 10) + 1)] {
            let home = tempfile::tempdir().unwrap();
            let content = vec![7; length];
            let script = with_free(&free.to_string(), &script("a1", "a", length).unwrap());
            let output = run(home.path(), &script, &content);
            assert!(output.status.success(), "{output:?}");
            let written = fs::read(home.path().join(FOLDER).join("a1/a")).unwrap();
            assert!(written == content, "{length}");
        }
    }

    #[test]
    fn writes_nothing_without_room_to_spare() {
        // A full disk, one KiB short, and one byte short. The longer file is more than a pipe
        // holds, so that input left unread shows.
        for (length, free) in [(1 << 20, 0), (1 << 20, (513 << 10) - 1), (1, 512 << 10)] {
            let home = tempfile::tempdir().unwrap();
            let old = home.path().join(FOLDER).join("old");
            fs::create_dir_all(&old).unwrap();
            age(&old, 40);
            let script = with_free(&free.to_string(), &script("a1", "a", length).unwrap());
            let (output, is_taken) = run_taking(home.path(), &script, &vec![7; length]);
            assert_eq!(output.status.code(), Some(NO_SPACE as i32), "{output:?}");
            assert_eq!(free_bytes(&output.stdout).unwrap(), free * 1024);
            assert!(is_taken, "{length} {free}");
            // The old folder went first, and nothing came.
            let left = fs::read_dir(home.path().join(FOLDER)).unwrap().count();
            assert_eq!(left, 0, "{length} {free}");
        }
    }

    #[test]
    fn writes_nothing_when_the_free_space_is_unknown() {
        let script = script("a1", "a", 1).unwrap();
        for unknown in [
            with_free("-", &script),
            format!("df() {{ return 1; }}\n{script}"),
        ] {
            let home = tempfile::tempdir().unwrap();
            let output = run(home.path(), &unknown, b"a");
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(!home.path().join(FOLDER).join("a1").exists());
        }
    }

    #[test]
    fn removes_only_attachment_folders_older_than_a_month() {
        let home = tempfile::tempdir().unwrap();
        let base = home.path().join(FOLDER);
        for folder in ["old", "recent"] {
            fs::create_dir_all(base.join(folder)).unwrap();
            fs::write(base.join(folder).join("f"), "x").unwrap();
        }
        fs::write(base.join("a-file"), "x").unwrap();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        symlink(&elsewhere, base.join("a-link")).unwrap();
        let beside = home.path().join(".cache/cm/plugin-1");
        fs::create_dir(&beside).unwrap();
        age(&base.join("old"), 40);
        age(&base.join("recent"), 20);
        age(&base.join("a-file"), 40);
        age(&elsewhere, 40);
        age(&beside, 40);

        let script = script("new", "n", 1).unwrap();
        assert!(run(home.path(), &script, b"n").status.success());
        assert!(!base.join("old").exists());
        for kept in [
            base.join("recent/f"),
            base.join("a-file"),
            base.join("new/n"),
            elsewhere,
            beside,
        ] {
            assert!(kept.exists(), "{}", kept.display());
        }
    }

    #[test]
    fn refuses_a_folder_that_is_a_link() {
        for linked in [".cache/cm", FOLDER] {
            let home = tempfile::tempdir().unwrap();
            let target = home.path().join("target");
            fs::create_dir(&target).unwrap();
            let link = home.path().join(linked);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            symlink(&target, &link).unwrap();
            let output = run(home.path(), &script("a1", "a", 1).unwrap(), b"a");
            assert!(!output.status.success(), "{linked}");
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0, "{linked}");
        }
    }

    #[test]
    fn takes_only_plain_names_and_homes() {
        for (folder, name) in [
            ("a1", ""),
            ("a1", ".."),
            ("a1", ".part"),
            ("a1", "a/b"),
            ("..", "a"),
            ("a/b", "a"),
        ] {
            assert!(script(folder, name, 0).is_err(), "{folder} {name}");
        }
        assert_eq!(home_from(b"/home/zoe\n").unwrap(), "/home/zoe");
        for bad in [
            &b"/home/zoe"[..],
            b"home/zoe\n",
            b"/home/a b\n",
            b"/home/a\"b\n",
            b"/home/../x\n",
            b"/home/a\nb\n",
            "/home/é\n".as_bytes(),
            b"\n",
        ] {
            assert!(home_from(bad).is_err(), "{bad:?}");
        }
    }
}
