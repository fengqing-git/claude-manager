//! What a machine offers (tar, compressors, hashing, GNU find) and what is at a path, in one
//! command.

use bytes::Bytes;

use crate::error::Error;
use crate::transfer::Shell;
use crate::transfer::pipe;
use crate::transfer::quote::{path_word, sh};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tools {
    /// The probe ran: the machine has a POSIX shell for our commands.
    pub(crate) shell: bool,
    pub(crate) tar: bool,
    pub(crate) gnu_find: bool,
    pub(crate) zstd: bool,
    pub(crate) gzip: bool,
    /// The command printing `<hex>  <path>` lines.
    pub(crate) sha256: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PathKind {
    Missing,
    File,
    Dir,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PathInfo {
    pub(crate) kind: PathKind,
    pub(crate) size: u64,
    pub(crate) mode: u32,
    pub(crate) mtime: i64,
}

const SCRIPT: &str = r#"p=$1
if [ -d "$p" ]; then k=d; elif [ -f "$p" ]; then k=f; elif [ -e "$p" ] || [ -L "$p" ]; then k=o; else k=-; fi
echo "kind $k"
if [ "$k" = f ]; then s=$(stat -c '%s %a %Y' -- "$p" 2>/dev/null || stat -f '%z %Lp %m' -- "$p" 2>/dev/null) && echo "stat $s"; fi
for t in tar gzip zstd sha256sum shasum; do command -v "$t" >/dev/null 2>&1 && echo "has $t"; done
find / -maxdepth 0 -printf '' >/dev/null 2>&1 && echo "has gnufind"
exit 0"#;

/// Probes `path` (and the machine's tools) with one command.
pub(crate) async fn probe(shell: &dyn Shell, path: &str) -> Result<(Tools, PathInfo), Error> {
    let command = sh(SCRIPT, &[path_word(path)]);
    let output = pipe::run(shell, &command, Bytes::new(), 64 * 1024).await?;
    Ok(parse(&String::from_utf8_lossy(&output)))
}

fn parse(output: &str) -> (Tools, PathInfo) {
    let mut tools = Tools::default();
    let mut info = PathInfo {
        kind: PathKind::Missing,
        size: 0,
        mode: 0o644,
        mtime: 0,
    };
    for line in output.lines() {
        let mut words = line.split_ascii_whitespace();
        match (words.next(), words.next()) {
            (Some("kind"), Some(kind)) => {
                tools.shell = true;
                info.kind = match kind {
                    "d" => PathKind::Dir,
                    "f" => PathKind::File,
                    "o" => PathKind::Other,
                    _ => PathKind::Missing,
                };
            }
            (Some("stat"), Some(size)) => {
                info.size = size.parse().unwrap_or(0);
                if let Some(mode) = words
                    .next()
                    .and_then(|mode| u32::from_str_radix(mode, 8).ok())
                {
                    info.mode = mode & 0o7777;
                }
                info.mtime = words.next().and_then(|time| time.parse().ok()).unwrap_or(0);
            }
            (Some("has"), Some(tool)) => match tool {
                "tar" => tools.tar = true,
                "gzip" => tools.gzip = true,
                "zstd" => tools.zstd = true,
                "sha256sum" => tools.sha256 = Some("sha256sum"),
                "shasum" if tools.sha256.is_none() => tools.sha256 = Some("shasum -a 256"),
                "gnufind" => tools.gnu_find = true,
                _ => {}
            },
            _ => {}
        }
    }
    (tools, info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_probe_output() {
        let (tools, info) = parse(
            "kind f\nstat 1234 644 1700000000\nhas tar\nhas shasum\nhas sha256sum\nhas gnufind\n",
        );
        assert!(tools.tar && tools.gnu_find && !tools.zstd);
        assert_eq!(tools.sha256, Some("sha256sum"));
        assert_eq!(
            info,
            PathInfo {
                kind: PathKind::File,
                size: 1234,
                mode: 0o644,
                mtime: 1_700_000_000
            }
        );
        let (_, missing) = parse("kind -\n");
        assert_eq!(missing.kind, PathKind::Missing);
    }
}
