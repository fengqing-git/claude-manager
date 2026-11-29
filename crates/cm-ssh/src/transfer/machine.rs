//! The machine side of a transfer: its shell, its pooled connections for SFTP (when it is
//! a server), and what it has (cached per connection).

use bytes::Bytes;

use crate::connection::Connection;
use crate::error::Error;
use crate::sftp::Sftp;
use crate::transfer::probe::{self, PathInfo, PathKind, Tools};
use crate::transfer::quote::{path_word, sftp_path, sh};
use crate::transfer::{Shell, pipe};

/// Channels a transfer fills a connection up to. OpenSSH's `MaxSessions` is 10, and a
/// session stays counted until its process has exited, a little after its channel closed:
/// this leaves room for that, the spare channel and the caller's other work.
pub(crate) const CHANNELS_PER_CONNECTION: usize = 6;

pub(crate) struct Machine<'a> {
    pub(crate) shell: &'a dyn Shell,
    pub(crate) connections: Vec<Connection>,
    /// On a Windows server, in SFTP's form (see `windows::sftp_form`).
    pub(crate) path: String,
    /// A Windows server: SFTP for files and folders, PowerShell for checksums.
    pub(crate) is_windows: bool,
}

impl<'a> Machine<'a> {
    pub(crate) fn has_sftp(&self) -> bool {
        !self.connections.is_empty()
    }

    /// Up to `count` shells for parallel streams, spread over the connections without
    /// taking any past [`CHANNELS_PER_CONNECTION`] (OpenSSH refuses an 11th session); at
    /// least one.
    pub(crate) fn shells(&self, count: usize) -> Vec<&dyn Shell> {
        let count = count.max(1);
        if self.connections.is_empty() {
            return vec![self.shell; count];
        }
        // One more for the spare channel each connection keeps open.
        let mut free: Vec<usize> = self
            .connections
            .iter()
            .map(|connection| {
                CHANNELS_PER_CONNECTION.saturating_sub(connection.open_channels() + 1)
            })
            .collect();
        let mut shells: Vec<&dyn Shell> = Vec::with_capacity(count);
        while shells.len() < count {
            let before = shells.len();
            for (connection, free) in self.connections.iter().zip(free.iter_mut()) {
                if *free > 0 && shells.len() < count {
                    *free -= 1;
                    shells.push(connection);
                }
            }
            if shells.len() == before {
                break;
            }
        }
        if shells.is_empty() {
            shells.push(&self.connections[0]);
        }
        shells
    }

    pub(crate) async fn sftp(&self) -> Result<Sftp, Error> {
        match self.connections.first() {
            Some(connection) => connection.sftp().await,
            None => Err(Error::unsupported("no SFTP on this machine")),
        }
    }

    /// The machine's tools, probed once per connection. A Windows server has none of them.
    pub(crate) async fn tools(&self) -> Result<Tools, Error> {
        if self.is_windows {
            return Ok(Tools::default());
        }
        match self.connections.first() {
            Some(connection) => connection
                .inner()
                .tools
                .get_or_try_init(|| async { Ok(probe::probe(self.shell, "/").await?.0) })
                .await
                .cloned(),
            None => Ok(probe::probe(self.shell, "/").await?.0),
        }
    }

    /// What is at `path`, with SFTP when there is a session (no command needed).
    pub(crate) async fn info(&self, sftp: Option<&Sftp>, path: &str) -> Result<PathInfo, Error> {
        if let Some(sftp) = sftp {
            return Ok(match sftp.stat_if_exists(&sftp_path(path)).await? {
                None => missing(),
                Some(attributes) => PathInfo {
                    kind: if attributes.is_dir() {
                        PathKind::Dir
                    } else if attributes.is_file() {
                        PathKind::File
                    } else {
                        PathKind::Other
                    },
                    size: attributes.size.unwrap_or(0),
                    mode: attributes.permissions.unwrap_or(0o644) & 0o7777,
                    mtime: i64::from(attributes.mtime.unwrap_or(0)),
                },
            });
        }
        let (tools, info) = probe::probe(self.shell, path).await?;
        if let Some(connection) = self.connections.first() {
            let _ = connection.inner().tools.set(tools);
        }
        Ok(info)
    }

    /// Runs a fixed script with `args` and returns its output.
    pub(crate) async fn script(
        &self,
        script: &str,
        args: &[String],
        stdin: Bytes,
    ) -> Result<Vec<u8>, Error> {
        pipe::run(self.shell, &sh(script, args), stdin, 64 * 1024 * 1024).await
    }

    pub(crate) async fn remove_tree(&self, path: &str) {
        let command = format!("rm -rf -- {}", path_word(path));
        if let Err(error) = pipe::run(self.shell, &command, Bytes::new(), 4096).await {
            tracing::debug!(%error, "could not remove a temporary folder");
        }
    }
}

const UPLOAD_SCRIPT: &str = r#"t=$1; f=$2; umask 077
cat > "$t" || { rm -f "$t"; exit 1; }
n=$(wc -c < "$t" | tr -d ' ')
[ "$n" = "$3" ] || { rm -f "$t"; echo "the upload was incomplete" >&2; exit 1; }
chmod "$4" "$t" 2>/dev/null
TZ=UTC0 touch -m -t "$5" "$t" 2>/dev/null
mv -f "$t" "$f" || { rm -f "$t"; exit 1; }"#;

/// Receives a file on stdin into `target` through a temporary name; the file only replaces
/// `target` when exactly `size` bytes arrived.
pub(crate) fn upload_command(target: &str, size: u64, mode: u32, mtime: i64) -> String {
    let (parent, name) = crate::transfer::remote_path::split(target);
    let temp =
        crate::transfer::remote_path::join(parent, &crate::transfer::local_io::temp_name(name));
    sh(
        UPLOAD_SCRIPT,
        &[
            path_word(&temp),
            path_word(target),
            size.to_string(),
            format!("{:o}", mode & 0o7777),
            utc_stamp(mtime),
        ],
    )
}

/// `touch -t` format in UTC: `YYYYMMDDhhmm.SS`.
pub(crate) fn utc_stamp(epoch: i64) -> String {
    let days = epoch.div_euclid(86_400);
    let seconds = epoch.rem_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}{:02}{:02}.{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn missing() -> PathInfo {
    PathInfo {
        kind: PathKind::Missing,
        size: 0,
        mode: 0o644,
        mtime: 0,
    }
}

/// Removes a remote temporary folder with a command when dropped (needs a connection,
/// since the transfer's borrowed shell is gone by then), unless disarmed.
pub(crate) struct RemoteTreeCleanup {
    connection: Option<Connection>,
    path: String,
}

impl RemoteTreeCleanup {
    pub(crate) fn new(machine: &Machine<'_>, path: &str) -> Self {
        Self {
            connection: machine.connections.first().cloned(),
            path: path.to_owned(),
        }
    }

    pub(crate) fn disarm(&mut self) {
        self.connection = None;
    }
}

impl Drop for RemoteTreeCleanup {
    fn drop(&mut self) {
        let Some(connection) = self.connection.take() else {
            return;
        };
        let command = format!("rm -rf -- {}", path_word(&self.path));
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _ = pipe::run(&connection, &command, Bytes::new(), 4096).await;
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_stamps_match_known_dates() {
        assert_eq!(utc_stamp(0), "197001010000.00");
        assert_eq!(utc_stamp(1_700_000_000), "202311142213.20");
        assert_eq!(utc_stamp(951_782_400), "200002290000.00");
    }
}
