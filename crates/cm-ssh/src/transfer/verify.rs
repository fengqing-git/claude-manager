//! SHA-256 comparison of what arrived with what was sent: computed locally in-process and
//! remotely with `sha256sum` or `shasum -a 256` (on Windows, PowerShell's `Get-FileHash`).

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use bytes::Bytes;
use sha2::{Digest, Sha256};

use crate::error::Error;
use crate::transfer::machine::Machine;
use crate::transfer::pipe;
use crate::transfer::quote::path_word;
use crate::transfer::safe_fs::{Kind, Tree};
use crate::transfer::stream::blocking_value;
use crate::transfer::upload::local_split;
use crate::transfer::windows::{self, Script};

const HASH_BUFFER: usize = 1024 * 1024;

pub(crate) async fn file_matches_local(
    machine: &Machine<'_>,
    remote: &str,
    local: &Path,
) -> Result<(), Error> {
    let remote_command = if machine.is_windows {
        windows::file_hash(remote)
    } else {
        let command = hash_command(machine).await?;
        Script {
            command: format!("{command} {}", path_operand(remote)),
            stdin: Bytes::new(),
        }
    };
    let local = local.to_path_buf();
    let (remote_output, local_hash) = tokio::join!(
        pipe::run(
            machine.shell,
            &remote_command.command,
            remote_command.stdin,
            64 * 1024
        ),
        blocking_value(move || hash_local_file(&local))
    );
    let remote_hash = first_hash(&remote_output?)?;
    if remote_hash != local_hash? {
        return Err(Error::remote(
            "the copy's SHA-256 does not match the original",
        ));
    }
    Ok(())
}

pub(crate) async fn folder_matches_local(
    machine: &Machine<'_>,
    remote: &str,
    local: &Path,
) -> Result<(), Error> {
    let remote_command = if machine.is_windows {
        windows::folder_hashes(remote)
    } else {
        let command = hash_command(machine).await?;
        Script {
            command: format!(
                "cd {} && find . -type f -exec {command} {{}} +",
                path_word(remote)
            ),
            stdin: Bytes::new(),
        }
    };
    let local = local.to_path_buf();
    let (remote_output, local_hashes) = tokio::join!(
        pipe::run(
            machine.shell,
            &remote_command.command,
            remote_command.stdin,
            256 * 1024 * 1024
        ),
        blocking_value(move || hash_local_folder(&local))
    );
    let remote_hashes = parse_listing(&remote_output?);
    let local_hashes = local_hashes?;
    if remote_hashes != local_hashes {
        let differing = local_hashes
            .iter()
            .filter(|(path, hash)| remote_hashes.get(*path) != Some(hash))
            .count();
        return Err(Error::remote(format!(
            "{differing} copied files do not match their SHA-256"
        )));
    }
    Ok(())
}

async fn hash_command(machine: &Machine<'_>) -> Result<&'static str, Error> {
    machine
        .tools()
        .await?
        .sha256
        .ok_or_else(|| Error::unsupported("the machine has no sha256sum or shasum to verify with"))
}

/// A path that cannot be mistaken for an option.
fn path_operand(path: &str) -> String {
    if path.starts_with('/') || path.starts_with('~') {
        path_word(path)
    } else {
        path_word(&format!("./{path}"))
    }
}

fn first_hash(output: &[u8]) -> Result<String, Error> {
    let text = String::from_utf8_lossy(output);
    text.split_ascii_whitespace()
        .next()
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .ok_or_else(|| Error::remote("unexpected SHA-256 output"))
}

fn parse_listing(output: &[u8]) -> BTreeMap<String, String> {
    String::from_utf8_lossy(output)
        .lines()
        .filter_map(|line| {
            let (hash, path) = line.split_once(char::is_whitespace)?;
            let path = path.trim_start_matches([' ', '*']).trim_start_matches("./");
            Some((path.to_owned(), hash.to_ascii_lowercase()))
        })
        .collect()
}

pub(crate) fn hash_local_file(path: &Path) -> std::io::Result<String> {
    let (parent, name) =
        local_split(path).map_err(|error| std::io::Error::other(error.to_string()))?;
    let tree = Tree::open(&parent)?;
    hash_reader(tree.open_read(&name)?)
}

fn hash_local_folder(path: &Path) -> std::io::Result<BTreeMap<String, String>> {
    let tree = Tree::open(path)?;
    let mut hashes = BTreeMap::new();
    for entry in tree.walk()? {
        if entry.kind == Kind::File {
            let hash = hash_reader(tree.open_read(&entry.path)?)?;
            hashes.insert(entry.path, hash);
        }
    }
    Ok(hashes)
}

pub(crate) fn hash_reader(mut reader: impl Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; HASH_BUFFER];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hash_tool_output() {
        let hash = "a".repeat(64);
        assert_eq!(
            first_hash(format!("{hash}  /x\n").as_bytes()).unwrap(),
            hash
        );
        assert!(first_hash(b"oops").is_err());
        let listing = parse_listing(format!("{hash}  ./d/x y\n{hash} *./z\n").as_bytes());
        assert_eq!(listing.get("d/x y"), Some(&hash));
        assert_eq!(listing.get("z"), Some(&hash));
        assert_eq!(path_operand("-rf"), "'./-rf'");
    }

    #[test]
    fn hashes_known_input() {
        assert_eq!(
            hash_reader(&b"abc"[..]).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
