//! Opening an uploaded page's zip the way the share server does: regular entries only, sizes
//! counted while decompressing, and the server's own rules for names (backend `docs/api.md`).
//! Kept apart from the daemon's own checks so a daemon mistake still shows up here.

use std::collections::HashSet;
use std::io::{Cursor, Read};

use super::failure::Failure;

const MIB: u64 = 1024 * 1024;
const MAX_FILES: usize = 200;
const MAX_FILE: u64 = 10 * MIB;
const MAX_TOTAL: u64 = 20 * MIB;
const EXTENSIONS: [&str; 30] = [
    "html", "htm", "css", "js", "mjs", "json", "map", "txt", "md", "csv", "svg", "png", "jpg",
    "jpeg", "gif", "webp", "avif", "ico", "woff", "woff2", "ttf", "otf", "mp3", "wav", "ogg",
    "mp4", "webm", "wasm", "glb", "gltf",
];

/// The files of a page, by path.
pub(super) fn open(zip: &[u8]) -> Result<Vec<(String, Vec<u8>)>, Failure> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(zip)).map_err(|_| rejected("", "content"))?;
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut total = 0u64;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|_| rejected("", "content"))?;
        let name = entry.name().map_err(|_| rejected("", "name"))?.into_owned();
        if entry.is_dir() {
            continue;
        }
        if entry.encrypted() {
            return Err(rejected(&name, "content"));
        }
        if entry.is_symlink() {
            return Err(rejected(&name, "link"));
        }
        if !is_valid(&name) {
            return Err(rejected(&name, "name"));
        }
        let extension = name
            .rsplit_once('.')
            .map(|(_, extension)| extension.to_ascii_lowercase())
            .unwrap_or_default();
        if !EXTENSIONS.contains(&extension.as_str()) {
            return Err(rejected(&name, "type"));
        }
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(rejected(&name, "duplicate"));
        }
        if files.len() >= MAX_FILES {
            return Err(too_large(MAX_FILES as u64));
        }
        let mut bytes = Vec::new();
        (&mut entry)
            .take(MAX_FILE + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| rejected(&name, "content"))?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(rejected(&name, "size"));
        }
        total += bytes.len() as u64;
        if total > MAX_TOTAL {
            return Err(too_large(MAX_TOTAL));
        }
        if matches!(
            extension.as_str(),
            "html" | "htm" | "css" | "js" | "mjs" | "json" | "map" | "txt" | "md" | "csv"
        ) && std::str::from_utf8(&bytes).is_err()
        {
            return Err(rejected(&name, "encoding"));
        }
        files.push((name, bytes));
    }
    if !files.iter().any(|(name, _)| name == "index.html") {
        return Err(rejected("", "entry"));
    }
    Ok(files)
}

fn is_valid(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    path.len() <= 255
        && segments.len() <= 8
        && segments.iter().all(|segment| {
            let mut bytes = segment.bytes();
            segment.len() <= 100
                && bytes
                    .next()
                    .is_some_and(|first| first.is_ascii_alphanumeric())
                && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        })
}

fn rejected(path: &str, reason: &str) -> Failure {
    Failure::new("page_file_rejected", "a file of the page is not allowed")
        .with_param("path", path)
        .with_param("reason", reason)
}

fn too_large(limit: u64) -> Failure {
    Failure::new("page_too_large", "the page is too large").with_param("limit", limit)
}
