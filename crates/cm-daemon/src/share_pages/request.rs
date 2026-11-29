//! What Claude asked of the `cm-pages` tools, checked: titles, where the content comes from,
//! when the link expires, and which page is meant.

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::rules::{MAX_EXPIRY_HOURS, MAX_INLINE_HTML, MAX_TITLE};
use super::server::{is_id, is_slug};

const MAX_PATH_BYTES: usize = 4096;

/// Where a page's files come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    /// An absolute, clean Linux path to an `.html` file or a folder.
    Path(String),
    Html(String),
}

/// When a link stops working.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Expiry {
    Never,
    At(Timestamp),
}

/// A page as Claude names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PageRef {
    Id(String),
    Slug(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Publish {
    pub(crate) title: String,
    pub(crate) content: Content,
    pub(crate) expires_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Update {
    pub(crate) page: PageRef,
    pub(crate) title: Option<String>,
    pub(crate) content: Option<Content>,
    pub(crate) expiry: Option<Expiry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PublishArguments {
    title: String,
    path: Option<String>,
    html: Option<String>,
    expires_in_hours: Option<f64>,
    expires_at: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UpdateArguments {
    page: String,
    title: Option<String>,
    path: Option<String>,
    html: Option<String>,
    expires_in_hours: Option<f64>,
    expires_at: Option<String>,
    never_expires: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PageArguments {
    page: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EnableArguments {
    page: String,
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

fn arguments<T: DeserializeOwned>(arguments: Value) -> Result<T, String> {
    let arguments = if arguments.is_null() {
        Value::Object(serde_json::Map::new())
    } else {
        arguments
    };
    serde_json::from_value(arguments)
        .map_err(|error| format!("the arguments are not valid: {error}"))
}

/// `publish_page`; relative paths start at `cwd`, the session's Linux folder.
pub(crate) fn publish(value: Value, cwd: &str, now: Timestamp) -> Result<Publish, String> {
    let given: PublishArguments = arguments(value)?;
    let content = content(given.path, given.html, cwd)?.ok_or(
        "give either path (an .html file or a folder in this Linux) or html (the whole page)",
    )?;
    let expires_at = match expiry(given.expires_in_hours, given.expires_at, None, now)? {
        Some(Expiry::At(at)) => Some(at),
        Some(Expiry::Never) | None => None,
    };
    Ok(Publish {
        title: title(&given.title)?,
        content,
        expires_at,
    })
}

/// `update_page`.
pub(crate) fn update(value: Value, cwd: &str, now: Timestamp) -> Result<Update, String> {
    let given: UpdateArguments = arguments(value)?;
    let update = Update {
        page: page(&given.page)?,
        title: given.title.as_deref().map(title).transpose()?,
        content: content(given.path, given.html, cwd)?,
        expiry: expiry(
            given.expires_in_hours,
            given.expires_at,
            given.never_expires,
            now,
        )?,
    };
    if update.title.is_none() && update.content.is_none() && update.expiry.is_none() {
        return Err("say what to change: title, new content (path or html), or the expiry (expires_in_hours, expires_at or never_expires)".into());
    }
    Ok(update)
}

/// `set_page_enabled`.
pub(crate) fn enable(value: Value) -> Result<(PageRef, bool), String> {
    let given: EnableArguments = arguments(value)?;
    Ok((page(&given.page)?, given.enabled))
}

/// `delete_page`.
pub(crate) fn target(value: Value) -> Result<PageRef, String> {
    let given: PageArguments = arguments(value)?;
    page(&given.page)
}

/// `list_pages`.
pub(crate) fn nothing(value: Value) -> Result<(), String> {
    arguments::<NoArguments>(value).map(|_| ())
}

fn title(title: &str) -> Result<String, String> {
    let title = title.trim();
    if !super::rules::is_display_text(title, MAX_TITLE) {
        return Err(format!(
            "title must be one line of 1 to {MAX_TITLE} characters, without invisible or direction marks"
        ));
    }
    Ok(title.to_owned())
}

fn content(
    path: Option<String>,
    html: Option<String>,
    cwd: &str,
) -> Result<Option<Content>, String> {
    match (path, html) {
        (Some(_), Some(_)) => Err("give path or html, not both".into()),
        (Some(path), None) => linux_path(&path, cwd).map(|path| Some(Content::Path(path))),
        (None, Some(html)) => {
            if html.trim().is_empty() {
                return Err("html is empty; give the whole page".into());
            }
            if html.len() > MAX_INLINE_HTML {
                return Err(format!(
                    "html may be at most {} KB; write the page to a file and give its path instead",
                    MAX_INLINE_HTML / 1024
                ));
            }
            Ok(Some(Content::Html(html)))
        }
        (None, None) => Ok(None),
    }
}

/// An absolute, clean Linux path; `.` and `..` are resolved by name.
fn linux_path(path: &str, cwd: &str) -> Result<String, String> {
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.chars().any(char::is_control)
        || path.starts_with('~')
    {
        return Err(format!(
            "path must be an absolute Linux path or relative to your working folder (~ is not expanded): {}",
            super::messages::shown(path)
        ));
    }
    let joined = if path.starts_with('/') {
        path.to_owned()
    } else {
        format!("{}/{path}", cwd.trim_end_matches('/'))
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in joined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    Ok(format!("/{}", parts.join("/")))
}

fn expiry(
    hours: Option<f64>,
    at: Option<String>,
    never: Option<bool>,
    now: Timestamp,
) -> Result<Option<Expiry>, String> {
    let never = never == Some(true);
    if usize::from(hours.is_some()) + usize::from(at.is_some()) + usize::from(never) > 1 {
        return Err("give only one of expires_in_hours, expires_at and never_expires".into());
    }
    let latest = now + SignedDuration::from_hours(MAX_EXPIRY_HOURS);
    let at = match (hours, at) {
        (Some(hours), _) => {
            if !(hours.is_finite() && hours > 0.0 && hours <= MAX_EXPIRY_HOURS as f64) {
                return Err(format!(
                    "expires_in_hours must be more than 0 and at most {MAX_EXPIRY_HOURS} (ten years)"
                ));
            }
            // Whole seconds, as the server keeps them.
            let seconds = (hours * 3600.0).round() as i64;
            Timestamp::from_second(now.as_second() + seconds.max(60))
                .map_err(|_| "expires_in_hours is out of range".to_owned())?
        }
        (None, Some(text)) => {
            let at: Timestamp = text.trim().parse().map_err(|_| {
                "expires_at must be a time with its zone, such as 2026-12-01T18:00:00+08:00 or 2026-12-01T10:00:00Z".to_owned()
            })?;
            if at <= now {
                return Err("expires_at is not in the future".into());
            }
            if at > latest {
                return Err("expires_at may be at most ten years away".into());
            }
            Timestamp::from_second(at.as_second()).unwrap_or(at)
        }
        (None, None) => return Ok(never.then_some(Expiry::Never)),
    };
    Ok(Some(Expiry::At(at)))
}

/// A page by its id, its 12-character slug, or its link.
fn page(given: &str) -> Result<PageRef, String> {
    let given = given.trim();
    let lowered = given.to_ascii_lowercase();
    if is_id(&lowered) {
        return Ok(PageRef::Id(lowered));
    }
    if is_slug(&lowered) {
        return Ok(PageRef::Slug(lowered));
    }
    let without_scheme = lowered
        .strip_prefix("https://")
        .or_else(|| lowered.strip_prefix("http://"))
        .unwrap_or(&lowered);
    let slug = without_scheme
        .split(['/', '?', '#'])
        .nth(1)
        .unwrap_or_default();
    if without_scheme.contains('/') && is_slug(slug) {
        return Ok(PageRef::Slug(slug.to_owned()));
    }
    Err(format!(
        "page must be the id, the link or the 12-character slug of one of your pages (list_pages shows them): {}",
        super::messages::shown(given)
    ))
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;
