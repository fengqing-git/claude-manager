//! How far the official installer's own download is, for a progress bar: the release
//! manifest's size of the file it fetches, and that file's size as it grows. A small script
//! in Linux asks the same manifests the installer reads and reports the file once a second.
//! Anything unexpected (another installer layout, no network) just means no known size.

use cm_guest::{Session, SessionEvent, SessionRequest};

use crate::install::FileProgress;
use crate::machine::Machine;

/// Runs as the user next to the installer; ends when its channel closes. Watches the latest
/// release; [`watch_script`] puts the release the account is held to in its place.
pub(crate) const WATCH_SCRIPT: &str = r#"base=https://downloads.claude.ai/claude-code-releases
case "$(uname -m)" in
    x86_64|amd64) platform=linux-x64 ;;
    aarch64|arm64) platform=linux-arm64 ;;
    *) exit 0 ;;
esac
size_of() {
    curl --proto =https --proto-redir =https -fsSL --max-time 30 "$1" 2>/dev/null | tr -d ' \t\r\n' |
        sed -n "s/.*\"$platform\":{[^{}]*\"size\":\([0-9][0-9]*\).*/\1/p"
}
version=$(curl --proto =https --proto-redir =https -fsSL --max-time 30 "$base/latest" 2>/dev/null) || exit 0
case "$version" in
    *[!0-9A-Za-z.+-]* | '') exit 0 ;;
esac
packed=$(size_of "$base/$version/manifest.zst.json")
plain=$(size_of "$base/$version/manifest.json")
file="$HOME/.claude/downloads/claude-$version-$platform"
while :; do
    if [ -n "$packed" ] && [ -f "$file.zst" ]; then
        echo "download $(stat -c %s -- "$file.zst" 2>/dev/null || echo 0) $packed"
    elif [ -n "$plain" ] && [ -f "$file" ]; then
        echo "download $(stat -c %s -- "$file" 2>/dev/null || echo 0) $plain"
    else
        echo "download-none"
    fi
    sleep 1
done
"#;

/// The lookup of the latest release in [`WATCH_SCRIPT`].
const LATEST_LOOKUP: &str = "version=$(curl --proto =https --proto-redir =https -fsSL --max-time 30 \"$base/latest\" 2>/dev/null) || exit 0\n";

/// What to watch: the latest release, as the official installer downloads it, or `pinned`,
/// which the account's own installer downloads.
pub(crate) fn watch_script(pinned: Option<cm_model::ClaudeVersion>) -> String {
    match pinned {
        None => WATCH_SCRIPT.to_owned(),
        Some(version) => WATCH_SCRIPT.replacen(
            LATEST_LOOKUP,
            &format!("version={}\n", cm_guest::quote(&version.to_string())),
            1,
        ),
    }
}

/// More than any Claude Code build; a bigger claim is not believed.
const MAX_TOTAL: u64 = 4 << 30;
const MAX_PARTIAL: usize = 256;

pub(crate) struct DownloadWatch {
    session: Option<Session>,
    partial: Vec<u8>,
    latest: Option<FileProgress>,
}

impl DownloadWatch {
    /// Never fails: without a watcher there is simply no known size.
    pub(crate) async fn start(machine: &Machine, pinned: Option<cm_model::ClaudeVersion>) -> Self {
        let session = match machine.connected_client().await {
            Ok(client) => client
                .session(SessionRequest {
                    cwd: machine.user.home.clone().into(),
                    argv: vec!["sh".into(), "-c".into(), watch_script(pinned)],
                    pty: None,
                    env: Vec::new(),
                })
                .await
                .inspect_err(
                    |error| tracing::debug!(%error, "cannot watch the installer's download"),
                )
                .ok(),
            Err(error) => {
                tracing::debug!(%error, "cannot watch the installer's download");
                None
            }
        };
        if let Some(session) = &session {
            let _ = session.input.eof().await;
        }
        Self {
            session,
            partial: Vec::new(),
            latest: None,
        }
    }

    /// Folds in what the watcher reported since the last call.
    pub(crate) fn current(&mut self) -> Option<FileProgress> {
        let mut ended = false;
        if let Some(session) = &mut self.session {
            while let Ok(event) = session.events.try_recv() {
                match event {
                    SessionEvent::Stdout(bytes) => self.partial.extend_from_slice(&bytes),
                    SessionEvent::Exit(_) => ended = true,
                    _ => {}
                }
            }
        }
        if ended {
            self.session = None;
        }
        while let Some(end) = self.partial.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            self.latest = fold(self.latest, &String::from_utf8_lossy(&line[..end]));
        }
        if self.partial.len() > MAX_PARTIAL {
            self.partial.clear();
        }
        self.latest
    }
}

/// A finished file stays finished: the installer unpacks and removes it afterwards.
fn fold(latest: Option<FileProgress>, line: &str) -> Option<FileProgress> {
    if latest.is_some_and(|latest| latest.done >= latest.total) {
        return latest;
    }
    let mut words = line.split(' ');
    match (words.next(), words.next(), words.next(), words.next()) {
        (Some("download"), Some(done), Some(total), None) => {
            let (Ok(done), Ok(total)) = (done.parse::<u64>(), total.parse::<u64>()) else {
                return latest;
            };
            (1..=MAX_TOTAL).contains(&total).then(|| FileProgress {
                done: done.min(total),
                total,
            })
        }
        (Some("download-none"), None, ..) => None,
        _ => latest,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress(done: u64, total: u64) -> Option<FileProgress> {
        Some(FileProgress { done, total })
    }

    #[test]
    fn follows_the_file_and_keeps_it_finished() {
        let mut latest = fold(None, "download-none");
        assert_eq!(latest, None);
        latest = fold(latest, "download 4096 102117787");
        assert_eq!(latest, progress(4096, 102_117_787));
        latest = fold(latest, "garbage");
        assert_eq!(latest, progress(4096, 102_117_787));
        latest = fold(latest, "download 102117787 102117787");
        // Unpacked and removed: still done.
        latest = fold(latest, "download-none");
        assert_eq!(latest, progress(102_117_787, 102_117_787));
    }

    #[test]
    fn distrusts_odd_numbers() {
        assert_eq!(fold(None, "download 5 0"), None);
        assert_eq!(fold(None, &format!("download 1 {}", MAX_TOTAL + 1)), None);
        assert_eq!(fold(None, "download 900 100"), progress(100, 100));
        assert_eq!(fold(None, "download -1 100"), None);
        assert_eq!(fold(None, "download 1 100 extra"), None);
    }

    #[test]
    fn a_held_release_is_watched_instead_of_the_latest() {
        assert!(WATCH_SCRIPT.contains(LATEST_LOOKUP));
        assert_eq!(watch_script(None), WATCH_SCRIPT);
        let pinned = watch_script(Some(cm_model::ClaudeVersion::MINIMUM));
        assert!(!pinned.contains("$base/latest"));
        assert!(pinned.contains("version='2.1.325'\n"));
        assert!(pinned.contains("$HOME/.claude/downloads/claude-$version-$platform"));
    }

    #[test]
    fn the_watcher_reads_the_installers_manifests_and_folder() {
        assert!(WATCH_SCRIPT.contains("$base/$version/manifest.zst.json"));
        assert!(WATCH_SCRIPT.contains("$base/$version/manifest.json"));
        assert!(WATCH_SCRIPT.contains("$HOME/.claude/downloads/claude-$version-$platform"));
        assert!(!WATCH_SCRIPT.contains("sudo"));
    }
}
