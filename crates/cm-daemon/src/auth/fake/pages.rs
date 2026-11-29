//! Share pages (backend `docs/api.md` §4.17) made from uploads (`page_uploads.rs`), changed,
//! listed and deleted. Tests read back each page's files to see what left the computer.

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::failure::Failure;
use super::http::{Call, Reply};
use super::random;
use super::state::State;

pub(super) const DEFAULT_QUOTA: u64 = 50 * 1024 * 1024;
pub(super) const DEFAULT_MAX_PAGES: u32 = 100;
const ORIGIN: &str = "http://localhost:58081";
const SLUG: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// A page as the stand-in server keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeSharePage {
    pub id: String,
    pub slug: String,
    pub user_id: String,
    pub title: String,
    pub enabled: bool,
    pub locked: bool,
    pub expires_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// `(path, bytes)` as unpacked.
    pub files: Vec<(String, Vec<u8>)>,
    /// `(id, name)` of the account it was published from.
    pub account: Option<(String, String)>,
}

impl FakeSharePage {
    fn bytes(&self) -> u64 {
        self.files.iter().map(|(_, bytes)| bytes.len() as u64).sum()
    }
}

#[derive(Default)]
pub(super) struct Pages {
    pub(super) pages: Vec<FakeSharePage>,
    pub(super) uploads: Vec<super::page_uploads::Upload>,
    /// When each user started uploads, for the hourly limit.
    pub(super) started: Vec<(String, Timestamp)>,
    /// Per user, as staff set it.
    pub(super) quotas: std::collections::HashMap<String, u64>,
    pub(super) max_pages: Option<u32>,
}

impl Pages {
    pub(super) fn unfinished(&self) -> usize {
        self.uploads.len()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NewPage {
    upload_id: String,
    title: String,
    #[serde(default)]
    expires_at: Option<Timestamp>,
    #[serde(default)]
    account: Option<AccountRef>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountRef {
    id: String,
    name: String,
}

fn quota(state: &State, user_id: &str) -> u64 {
    state
        .pages
        .quotas
        .get(user_id)
        .copied()
        .unwrap_or(DEFAULT_QUOTA)
}

fn used(state: &State, user_id: &str) -> u64 {
    state
        .pages
        .pages
        .iter()
        .filter(|page| page.user_id == user_id)
        .map(FakeSharePage::bytes)
        .sum()
}

fn check_room(
    state: &State,
    user_id: &str,
    freed: u64,
    files: &[(String, Vec<u8>)],
) -> Result<(), Failure> {
    let needed: u64 = files.iter().map(|(_, bytes)| bytes.len() as u64).sum();
    let used = used(state, user_id) - freed;
    let limit = quota(state, user_id);
    if used + needed > limit {
        return Err(Failure::new("page_quota_exceeded", "over the quota")
            .with_param("limit", limit)
            .with_param("used", used)
            .with_param("needed", needed));
    }
    Ok(())
}

fn check_title(title: &str) -> Result<String, Failure> {
    let title = title.trim();
    let length = title.chars().count();
    if length == 0 || length > 120 || title.chars().any(char::is_control) {
        return Err(Failure::invalid("title").with_param("field", "title"));
    }
    Ok(title.to_owned())
}

fn check_expiry(state: &State, at: Option<Timestamp>) -> Result<Option<Timestamp>, Failure> {
    let now = state.now();
    match at {
        Some(at) if at <= now || at > now + SignedDuration::from_hours(24 * 3653) => {
            Err(Failure::invalid("expiresAt").with_param("field", "expiresAt"))
        }
        other => Ok(other),
    }
}

pub(super) fn create(state: &mut State, user_id: &str, call: &Call) -> Result<Reply, Failure> {
    let new: NewPage = call.json()?;
    let title = check_title(&new.title)?;
    let expires_at = check_expiry(state, new.expires_at)?;
    let files = super::page_uploads::take_upload(state, user_id, &new.upload_id)?;
    let max = state.pages.max_pages.unwrap_or(DEFAULT_MAX_PAGES);
    let count = state
        .pages
        .pages
        .iter()
        .filter(|page| page.user_id == user_id)
        .count();
    if count >= max as usize {
        return Err(Failure::new("page_limit_reached", "too many pages").with_param("limit", max));
    }
    check_room(state, user_id, 0, &files)?;
    let now = state.now();
    let slug = loop {
        let slug = random::text(SLUG, 12);
        if !state.pages.pages.iter().any(|page| page.slug == slug) {
            break slug;
        }
    };
    let page = FakeSharePage {
        id: uuid::Uuid::new_v4().to_string(),
        slug,
        user_id: user_id.to_owned(),
        title,
        enabled: true,
        locked: false,
        expires_at,
        created_at: now,
        updated_at: now,
        files,
        account: new.account.map(|account| (account.id, account.name)),
    };
    let answer = view(state, &page);
    state.pages.pages.push(page);
    Reply::json(&answer)
}

fn page_of<'a>(
    state: &'a mut State,
    user_id: &str,
    id: &str,
) -> Result<&'a mut FakeSharePage, Failure> {
    state
        .pages
        .pages
        .iter_mut()
        .find(|page| page.id == id && page.user_id == user_id)
        .ok_or_else(Failure::not_found)
}

pub(super) fn change(
    state: &mut State,
    user_id: &str,
    id: &str,
    call: &Call,
) -> Result<Reply, Failure> {
    let body: Map<String, Value> = call.json()?;
    if body
        .keys()
        .any(|key| !["title", "uploadId", "expiresAt", "enabled"].contains(&key.as_str()))
    {
        return Err(Failure::invalid("unknown field"));
    }
    let current = page_of(state, user_id, id)?.clone();
    let title = match body.get("title") {
        Some(Value::String(title)) => Some(check_title(title)?),
        Some(_) => return Err(Failure::invalid("title").with_param("field", "title")),
        None => None,
    };
    let expires_at = match body.get("expiresAt") {
        Some(Value::Null) => Some(None),
        Some(Value::String(at)) => {
            let at: Timestamp = at
                .parse()
                .map_err(|_| Failure::invalid("expiresAt").with_param("field", "expiresAt"))?;
            Some(check_expiry(state, Some(at))?)
        }
        Some(_) => return Err(Failure::invalid("expiresAt").with_param("field", "expiresAt")),
        None => None,
    };
    let enabled = match body.get("enabled") {
        Some(Value::Bool(true)) if current.locked => {
            return Err(Failure::new("page_locked", "staff turned the page off"));
        }
        Some(Value::Bool(enabled)) => Some(*enabled),
        Some(_) => return Err(Failure::invalid("enabled").with_param("field", "enabled")),
        None => None,
    };
    let files = match body.get("uploadId") {
        Some(Value::String(upload)) => {
            let files = super::page_uploads::take_upload(state, user_id, upload)?;
            check_room(state, user_id, current.bytes(), &files)?;
            Some(files)
        }
        Some(_) => return Err(Failure::invalid("uploadId").with_param("field", "uploadId")),
        None => None,
    };
    let now = state.now();
    let page = page_of(state, user_id, id)?;
    if let Some(title) = title {
        page.title = title;
        page.updated_at = now;
    }
    if let Some(files) = files {
        page.files = files;
        page.updated_at = now;
    }
    if let Some(expires_at) = expires_at {
        page.expires_at = expires_at;
    }
    if let Some(enabled) = enabled {
        page.enabled = enabled;
    }
    let page = page.clone();
    Reply::json(&view(state, &page))
}

pub(super) fn list(state: &State, user_id: &str) -> Result<Reply, Failure> {
    let mut pages: Vec<&FakeSharePage> = state
        .pages
        .pages
        .iter()
        .filter(|page| page.user_id == user_id)
        .collect();
    pages.sort_by_key(|page| std::cmp::Reverse(page.updated_at));
    let quota = quota(state, user_id);
    let max = state.pages.max_pages.unwrap_or(DEFAULT_MAX_PAGES);
    Reply::json(&json!({
        "pages": pages.iter().map(|page| view(state, page)).collect::<Vec<_>>(),
        "usage": {"pages": pages.len(), "bytes": used(state, user_id), "quotaBytes": quota, "maxPages": max},
        "limits": {"maxPageBytes": 20 * 1024 * 1024, "maxFiles": 200, "maxFileBytes": 10 * 1024 * 1024, "maxPages": max, "quotaBytes": quota},
    }))
}

pub(super) fn get(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    let page = page_of(state, user_id, id)?.clone();
    let mut answer = view(state, &page);
    answer["files"] = json!(
        page.files
            .iter()
            .map(|(path, bytes)| json!({"path": path, "size": bytes.len()}))
            .collect::<Vec<_>>()
    );
    Reply::json(&answer)
}

pub(super) fn delete(state: &mut State, user_id: &str, id: &str) -> Result<Reply, Failure> {
    page_of(state, user_id, id)?;
    state.pages.pages.retain(|page| page.id != id);
    Ok(Reply::Empty)
}

fn view(state: &State, page: &FakeSharePage) -> Value {
    let now = state.now();
    let banned = state.user(&page.user_id).is_some_and(|user| user.banned);
    let status = if !page.enabled || banned {
        "disabled"
    } else if page.expires_at.is_some_and(|at| at <= now) {
        "expired"
    } else {
        "active"
    };
    json!({
        "id": page.id,
        "slug": page.slug,
        "url": format!("{ORIGIN}/{}", page.slug),
        "title": page.title,
        "enabled": page.enabled,
        "locked": page.locked,
        "status": status,
        "expiresAt": page.expires_at,
        "createdAt": page.created_at,
        "updatedAt": page.updated_at,
        "bytes": page.bytes(),
        "files": page.files.len(),
        "account": page.account.as_ref().map(|(id, name)| json!({"id": id, "name": name})),
    })
}
