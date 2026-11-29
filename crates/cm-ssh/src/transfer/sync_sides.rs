//! The two ends of a sync: listing, hashing and deleting on this computer and on the
//! machine.

use std::collections::HashMap;
use std::path::PathBuf;

use bytes::Bytes;

use crate::error::Error;
use crate::sftp::Sftp;
use crate::transfer::listing;
use crate::transfer::machine::Machine;
use crate::transfer::probe::{self, PathKind, Tools};
use crate::transfer::quote::{path_word, sftp_path};
use crate::transfer::remote_path::join;
use crate::transfer::safe_fs::{Entry, Kind, Tree};
use crate::transfer::stream::blocking_value;
use crate::transfer::sync::not_a_folder;
use crate::transfer::tree::name_list;
use crate::transfer::{pipe, verify, windows};

/// Removals in flight over SFTP.
const REMOVE_DEPTH: usize = 64;

pub(crate) async fn list_local(root: PathBuf, must_exist: bool) -> Result<Vec<Entry>, Error> {
    blocking_value(move || match Tree::open(&root) {
        Ok(tree) => tree.walk(),
        Err(error) if !must_exist && error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    })
    .await
}

pub(crate) async fn hash_local(
    root: PathBuf,
    paths: Vec<String>,
) -> Result<HashMap<String, String>, Error> {
    blocking_value(move || {
        let tree = Tree::open(&root)?;
        let mut hashes = HashMap::new();
        for path in paths {
            let hash = verify::hash_reader(tree.open_read(&path)?)?;
            hashes.insert(path, hash);
        }
        Ok(hashes)
    })
    .await
}

/// The machine end of a sync.
pub(crate) struct RemoteSide {
    sftp: Option<Sftp>,
    pub(crate) tools: Tools,
    pub(crate) kind: PathKind,
    /// Listed together with the probe (two commands at once).
    listing: Option<Vec<Entry>>,
}

impl RemoteSide {
    /// The probe (tools and what the path is) and the listing run at once; SFTP is only
    /// started for a server without a usable shell.
    pub(crate) async fn open(machine: &Machine<'_>) -> Result<Self, Error> {
        if machine.is_windows {
            return Self::over_sftp(machine).await;
        }
        let (probed, listed) = tokio::join!(
            probe::probe(machine.shell, &machine.path),
            listing::by_command(machine.shell, &machine.path)
        );
        match probed {
            Ok((tools, info)) if tools.shell => {
                if let Some(connection) = machine.connections.first() {
                    let _ = connection.inner().tools.set(tools.clone());
                }
                let listing = match info.kind {
                    PathKind::Dir => Some(listed?),
                    _ => None,
                };
                if matches!(info.kind, PathKind::File | PathKind::Other) {
                    return Err(not_a_folder(&machine.path));
                }
                Ok(Self {
                    sftp: None,
                    tools,
                    kind: info.kind,
                    listing,
                })
            }
            result if !machine.has_sftp() => Err(result
                .err()
                .unwrap_or_else(|| Error::unsupported("the machine has no usable shell"))),
            _ => Self::over_sftp(machine).await,
        }
    }

    /// For a server without a usable shell (a Windows server, say): SFTP alone.
    async fn over_sftp(machine: &Machine<'_>) -> Result<Self, Error> {
        let sftp = machine.sftp().await?;
        let kind = machine.info(Some(&sftp), &machine.path).await?.kind;
        if matches!(kind, PathKind::File | PathKind::Other) {
            return Err(not_a_folder(&machine.path));
        }
        Ok(Self {
            sftp: Some(sftp),
            tools: Tools::default(),
            kind,
            listing: None,
        })
    }

    /// The SFTP session, for a server without a usable shell.
    pub(crate) fn sftp(&self) -> Option<&Sftp> {
        self.sftp.as_ref()
    }

    pub(crate) async fn list(&mut self, machine: &Machine<'_>) -> Result<Vec<Entry>, Error> {
        if self.kind == PathKind::Missing {
            return Ok(Vec::new());
        }
        if let Some(listing) = self.listing.take() {
            return Ok(listing);
        }
        listing::list(machine, self.sftp.as_ref(), &machine.path, &self.tools).await
    }

    pub(crate) async fn hash(
        &self,
        machine: &Machine<'_>,
        paths: Vec<String>,
    ) -> Result<HashMap<String, String>, Error> {
        if paths.is_empty() || self.kind == PathKind::Missing {
            return Ok(HashMap::new());
        }
        let (command, mut stdin) = if machine.is_windows {
            let script = windows::hashes(&machine.path);
            (script.command, script.stdin.to_vec())
        } else {
            let tool = self
                .tools
                .sha256
                .ok_or_else(|| Error::unsupported("the machine has no sha256sum or shasum"))?;
            let command = format!("cd {} && xargs -0 {tool} --", path_word(&machine.path));
            (command, Vec::new())
        };
        stdin.extend(paths.iter().flat_map(|path| path.bytes().chain([0])));
        let output = pipe::run(
            machine.shell,
            &command,
            Bytes::from(stdin),
            256 * 1024 * 1024,
        )
        .await?;
        Ok(String::from_utf8_lossy(&output)
            .lines()
            .filter_map(|line| {
                let (hash, path) = line.split_once(char::is_whitespace)?;
                Some((
                    path.trim_start_matches([' ', '*']).to_owned(),
                    hash.to_ascii_lowercase(),
                ))
            })
            .collect())
    }

    pub(crate) async fn delete(
        &self,
        machine: &Machine<'_>,
        entries: &[Entry],
    ) -> Result<(), Error> {
        if entries.is_empty() {
            return Ok(());
        }
        if let Some(sftp) = &self.sftp {
            let root = sftp_path(&machine.path);
            let (files, folders): (Vec<&Entry>, Vec<&Entry>) =
                entries.iter().partition(|entry| entry.kind != Kind::Dir);
            for chunk in files.chunks(REMOVE_DEPTH) {
                let paths: Vec<String> =
                    chunk.iter().map(|entry| join(&root, &entry.path)).collect();
                futures::future::try_join_all(paths.iter().map(|path| sftp.remove(path))).await?;
            }
            for folder in folders {
                // A folder that still holds excluded files stays.
                if let Err(error) = sftp.rmdir(&join(&root, &folder.path)).await {
                    tracing::debug!(%error, "kept a folder");
                }
            }
            return Ok(());
        }
        let (files, folders): (Vec<Entry>, Vec<Entry>) = entries
            .iter()
            .cloned()
            .partition(|entry| entry.kind != Kind::Dir);
        let root = path_word(&machine.path);
        for (list, tool) in [(files, "rm -f --"), (folders, "rmdir --")] {
            if list.is_empty() {
                continue;
            }
            let command = format!("cd {root} && xargs -0 {tool} 2>/dev/null; exit 0");
            pipe::run(
                machine.shell,
                &command,
                Bytes::from(name_list(&list)),
                64 * 1024,
            )
            .await?;
        }
        Ok(())
    }
}

pub(crate) async fn delete_local(root: PathBuf, entries: Vec<Entry>) -> Result<(), Error> {
    if entries.is_empty() {
        return Ok(());
    }
    blocking_value(move || {
        let tree = Tree::open(&root)?;
        for entry in entries {
            let removed = match entry.kind {
                Kind::Dir => tree.remove_dir(&entry.path),
                _ => tree.remove_file(&entry.path),
            };
            match removed {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                // A folder that still holds excluded files stays.
                Err(error) if entry.kind == Kind::Dir => tracing::debug!(%error, "kept a folder"),
                Err(error) => return Err(error),
            }
        }
        Ok(())
    })
    .await
}
