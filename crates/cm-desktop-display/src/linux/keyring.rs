//! The login keyring that keeps Claude Desktop's sign-in and the key to Google Chrome's cookies
//! and saved passwords, unlocked with the password this computer keeps for the account. Each
//! session runs a keyring daemon of its own on its own bus; the two apps' sessions share the
//! keyring's file, which the daemons read again before they search or add. A keyring made with
//! another password (this computer lost its copy) is moved aside rather than left to ask the
//! person in a window of its own; Claude then asks them to sign in again, and Chrome's sites do.

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use zeroize::Zeroizing;

const TIMEOUT: Duration = Duration::from_secs(10);
/// The launcher's password is 64 hex characters; anything far longer is not one.
const MAX_SECRET_BYTES: u64 = 4096;
const COLLECTION: &str = "/org/freedesktop/secrets/collection/login";

pub(crate) fn unlock(dir: &Path) {
    let Some(secret) = read_secret(&dir.join("unlock")) else {
        return;
    };
    // A wrong password may or may not fail the command; the keyring's state tells.
    run_unlock(&secret, false);
    if is_locked() != Some(true) {
        return;
    }
    let Some(moved) = move_aside() else {
        eprintln!(
            "cm-desktop-display: the login keyring stays locked and could not be moved aside"
        );
        return;
    };
    let is_open = run_unlock(&secret, true) && is_locked() == Some(false);
    eprintln!(
        "cm-desktop-display: the login keyring did not open with this computer's password; moved it to {} and {}",
        moved
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?"),
        if is_open {
            "made a new one"
        } else {
            "could not make a new one"
        }
    );
}

fn read_secret(fifo: &Path) -> Option<Zeroizing<Vec<u8>>> {
    let mut secret = Zeroizing::new(Vec::new());
    let read =
        File::open(fifo).and_then(|file| file.take(MAX_SECRET_BYTES).read_to_end(&mut secret));
    match read {
        Ok(_) if !secret.is_empty() => Some(secret),
        Ok(_) => {
            eprintln!("cm-desktop-display: the keyring password is empty");
            None
        }
        Err(error) => {
            eprintln!("cm-desktop-display: no keyring password: {error}");
            None
        }
    }
}

/// `gnome-keyring-daemon --unlock` (with `--replace` to start over); false when it failed.
fn run_unlock(secret: &[u8], is_replacing: bool) -> bool {
    let mut command = Command::new("gnome-keyring-daemon");
    if is_replacing {
        command.arg("--replace");
    }
    let child = command
        .args(["--unlock", "--components=secrets"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) => {
            eprintln!("cm-desktop-display: could not start the keyring: {error}");
            return false;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(secret);
    }
    let deadline = Instant::now() + TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return true,
            Ok(Some(status)) => {
                eprintln!("cm-desktop-display: unlocking the keyring failed: {status}");
                return false;
            }
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                eprintln!("cm-desktop-display: unlocking the keyring timed out");
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Whether the login keyring is locked, asked of the running daemon only (never one D-Bus
/// would start without the password); `None` when that cannot be told.
fn is_locked() -> Option<bool> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let output = Command::new("busctl")
            .args([
                "--user",
                "--auto-start=no",
                "get-property",
                "org.freedesktop.secrets",
                COLLECTION,
                "org.freedesktop.Secret.Collection",
                "Locked",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        match String::from_utf8_lossy(&output.stdout).trim() {
            "b true" => return Some(true),
            "b false" => return Some(false),
            _ if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => return None,
        }
    }
}

/// Renames `login.keyring` to `login.keyring.unusable-<seconds>`; nothing is deleted.
fn move_aside() -> Option<PathBuf> {
    let data = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")))?;
    let keyring = data.join("keyrings/login.keyring");
    let seconds = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let moved = keyring.with_file_name(format!("login.keyring.unusable-{seconds}"));
    if moved.exists() {
        return None;
    }
    std::fs::rename(&keyring, &moved).ok()?;
    Some(moved)
}
