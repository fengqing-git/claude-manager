//! `tool_end.detail`: what a finished call gave back, as the plugin read it from the CLI's typed
//! result (`toolDetail.ts`). The plugin already cuts everything to these bounds; anything that
//! still passes one, or has another shape, is left out whole.

use serde::Serialize;
use serde_json::Value;

use super::values::{Object, array, bounded, count, has_control, is_js_space, is_nullish, object};

const MAX_STDOUT_UNITS: usize = 65_536;
const MAX_STDERR_UNITS: usize = 16_384;
const MAX_NOTE_UNITS: usize = 300;
const MAX_PATH_UNITS: usize = 4096;
const MAX_HUNKS: usize = 40;
const MAX_PATCH_LINES: usize = 2000;
const MAX_LINE_UNITS: usize = 1000;
const MAX_PATCH_UNITS: usize = 200_000;
const MAX_SOURCES: usize = 20;
const MAX_TITLE_UNITS: usize = 300;
const MAX_QUERY_UNITS: usize = 2000;
const MAX_URL_UNITS: usize = 2048;
const MAX_IMAGE_DATA_UNITS: usize = 524_288;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ToolDetail {
    Bash {
        stdout: String,
        stderr: String,
        is_interrupted: bool,
        note: String,
        cut_chars: u64,
    },
    Patch {
        path: String,
        hunks: Vec<PatchHunk>,
        is_new_file: bool,
        cut_lines: u64,
    },
    Sources {
        query: String,
        sources: Vec<SourceLink>,
    },
    Fetch {
        url: String,
        code: Option<u64>,
        bytes: Option<u64>,
    },
    Image {
        media_type: ImageMediaType,
        data: Option<String>,
        bytes: Option<u64>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchHunk {
    pub old_start: u64,
    pub old_lines: u64,
    pub new_start: u64,
    pub new_lines: u64,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceLink {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ImageMediaType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/gif")]
    Gif,
    #[serde(rename = "image/webp")]
    Webp,
}

/// `None` and `null` read as none; anything but a count is a bad shape (`Err`).
fn optional_count(value: Option<&Value>) -> Result<Option<u64>, ()> {
    if is_nullish(value) {
        Ok(None)
    } else {
        count(value).map(Some).ok_or(())
    }
}

/// JavaScript's `raw.x ?? fallback`, for a count.
fn count_or_zero(value: Option<&Value>) -> Option<u64> {
    if is_nullish(value) {
        Some(0)
    } else {
        count(value)
    }
}

/// Only an http(s) address is ever offered to open.
pub(crate) fn web_url(value: Option<&Value>) -> Option<String> {
    let url = bounded(value, MAX_URL_UNITS)?;
    let rest = ["http://", "https://"].iter().find_map(|scheme| {
        url.get(..scheme.len())
            .filter(|head| head.eq_ignore_ascii_case(scheme))
            .map(|_| &url[scheme.len()..])
    })?;
    let is_sound = !rest.is_empty() && !rest.chars().any(is_js_space) && !has_control(&url);
    is_sound.then_some(url)
}

fn is_base64(data: &str) -> bool {
    let body = data.trim_end_matches('=');
    !body.is_empty()
        && data.len() - body.len() <= 2
        && body
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/')
}

fn parse_bash(raw: &Object) -> Option<ToolDetail> {
    let stdout = bounded(raw.get("stdout"), MAX_STDOUT_UNITS)?;
    let stderr = bounded(raw.get("stderr"), MAX_STDERR_UNITS)?;
    let note = match raw.get("note") {
        None => String::new(),
        note => bounded(note, MAX_NOTE_UNITS)?,
    };
    let cut_chars = count_or_zero(raw.get("cut"))?;
    let is_interrupted = raw.get("interrupted")?.as_bool()?;
    Some(ToolDetail::Bash {
        stdout,
        stderr,
        is_interrupted,
        note,
        cut_chars,
    })
}

fn parse_hunk(raw: &Value) -> Option<PatchHunk> {
    let raw = raw.as_object()?;
    let lines = array(raw.get("lines"))?
        .iter()
        .map(|line| bounded(Some(line), MAX_LINE_UNITS))
        .collect::<Option<Vec<_>>>()?;
    Some(PatchHunk {
        old_start: count(raw.get("oldStart"))?,
        old_lines: count(raw.get("oldLines"))?,
        new_start: count(raw.get("newStart"))?,
        new_lines: count(raw.get("newLines"))?,
        lines,
    })
}

fn parse_patch(raw: &Object) -> Option<ToolDetail> {
    let path = bounded(raw.get("path"), MAX_PATH_UNITS).filter(|path| !path.is_empty())?;
    let cut_lines = count_or_zero(raw.get("cut"))?;
    let is_new_file = match raw.get("created") {
        created if is_nullish(created) => false,
        created => created?.as_bool()?,
    };
    let items = array(raw.get("hunks")).filter(|items| items.len() <= MAX_HUNKS)?;
    let mut hunks = Vec::with_capacity(items.len());
    let (mut lines, mut units) = (0, 0);
    for item in items {
        let hunk = parse_hunk(item)?;
        lines += hunk.lines.len();
        units += hunk
            .lines
            .iter()
            .map(|line| super::values::utf16_len(line))
            .sum::<usize>();
        if lines > MAX_PATCH_LINES || units > MAX_PATCH_UNITS {
            return None;
        }
        hunks.push(hunk);
    }
    Some(ToolDetail::Patch {
        path,
        hunks,
        is_new_file,
        cut_lines,
    })
}

fn parse_sources(raw: &Object) -> Option<ToolDetail> {
    let query = match raw.get("query") {
        None => String::new(),
        query => bounded(query, MAX_QUERY_UNITS)?,
    };
    let items = array(raw.get("sources")).filter(|items| items.len() <= MAX_SOURCES)?;
    let sources = items
        .iter()
        .map(|item| {
            let item = item.as_object()?;
            Some(SourceLink {
                title: bounded(item.get("title"), MAX_TITLE_UNITS)?,
                url: web_url(item.get("url"))?,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(ToolDetail::Sources { query, sources })
}

fn parse_fetch(raw: &Object) -> Option<ToolDetail> {
    Some(ToolDetail::Fetch {
        url: web_url(raw.get("url"))?,
        code: optional_count(raw.get("code")).ok()?,
        bytes: optional_count(raw.get("bytes")).ok()?,
    })
}

const IMAGE_TYPES: &[(&str, ImageMediaType)] = &[
    ("image/png", ImageMediaType::Png),
    ("image/jpeg", ImageMediaType::Jpeg),
    ("image/gif", ImageMediaType::Gif),
    ("image/webp", ImageMediaType::Webp),
];

fn parse_image(raw: &Object) -> Option<ToolDetail> {
    let media_type = super::values::one_of(raw.get("mediaType"), IMAGE_TYPES)?;
    let bytes = optional_count(raw.get("bytes")).ok()?;
    let data = match raw.get("data") {
        data if is_nullish(data) => None,
        data => Some(bounded(data, MAX_IMAGE_DATA_UNITS).filter(|data| is_base64(data))?),
    };
    Some(ToolDetail::Image {
        media_type,
        data,
        bytes,
    })
}

/// `tool_end.detail`; `None` for anything not exactly as agreed.
pub(crate) fn parse_tool_detail(raw: Option<&Value>) -> Option<ToolDetail> {
    let raw = object(raw)?;
    match raw.get("kind")?.as_str()? {
        "bash" => parse_bash(raw),
        "patch" => parse_patch(raw),
        "sources" => parse_sources(raw),
        "fetch" => parse_fetch(raw),
        "image" => parse_image(raw),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn detail(value: Value) -> Option<ToolDetail> {
        parse_tool_detail(Some(&value))
    }

    #[test]
    fn reads_each_kind_as_agreed() {
        assert!(
            detail(json!({ "kind": "bash", "stdout": "", "stderr": "", "interrupted": false }))
                .is_some()
        );
        assert!(detail(json!({ "kind": "patch", "path": "/a", "hunks": [] })).is_some());
        assert!(detail(json!({ "kind": "sources", "sources": [] })).is_some());
        assert!(detail(json!({ "kind": "fetch", "url": "HTTPS://x" })).is_some());
        assert!(
            detail(json!({ "kind": "image", "mediaType": "image/png", "data": "iVBO" })).is_some()
        );
    }

    #[test]
    fn leaves_out_anything_of_another_shape() {
        for value in [
            json!({ "kind": "bash", "stdout": "", "stderr": "", "interrupted": "no" }),
            json!({ "kind": "bash", "stdout": "", "stderr": "", "interrupted": false, "note": null }),
            json!({ "kind": "patch", "path": "", "hunks": [] }),
            json!({ "kind": "patch", "path": "/a", "hunks": [{ "oldStart": 1 }] }),
            json!({ "kind": "fetch", "url": "javascript:alert(1)" }),
            json!({ "kind": "fetch", "url": "https://a b" }),
            json!({ "kind": "fetch", "url": "https://x", "code": -1 }),
            json!({ "kind": "image", "mediaType": "image/svg+xml" }),
            json!({ "kind": "image", "mediaType": "image/png", "data": "<svg>" }),
            json!({ "kind": "video" }),
        ] {
            assert!(detail(value.clone()).is_none(), "{value}");
        }
    }
}
