//! The store's tools: each one a request or two to `/v1/developer/*` as the member signed in,
//! answered as the store's own developer MCP answers it. What members wrote comes back wrapped
//! (`crate::developer::fence`); a key never comes back at all.

use std::collections::BTreeMap;
use std::path::Path;

use cm_proto::{ApplyAsDeveloper, DeveloperApplicationState, DeveloperKey};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use super::catalog::*;
use super::submit::{self, Sending};
use crate::auth::Refusal;
use crate::developer::account;
use crate::developer::api::{Request, StoreApi, with_query};
use crate::developer::fence::{Untrusted, Writers};
use crate::developer::profile::{self, AVATAR, LinkChange, PROFILE, PictureProblem};
use crate::plugins::dev::tools::{Failure, Origin};

pub(super) const ME: &str = "/v1/developer/me";
pub(super) const PLUGINS: &str = "/v1/developer/plugins";
pub(super) const SUBMISSIONS: &str = "/v1/developer/submissions";
/// Submissions `plugin_status` shows for a slug, the newest first.
const RECENT: usize = 5;
/// Pages of plugins looked through for one slug: 50 each.
const MAX_PAGES: usize = 40;
const LANGUAGES: [&str; 4] = ["zh-TW", "zh-CN", "en", "ja"];

/// Who calls, and from where.
pub(super) struct Caller<'a> {
    pub(super) store: &'a dyn StoreApi,
    pub(super) origin: Origin<'a>,
    pub(super) home: Option<&'a Path>,
}

impl Caller<'_> {
    pub(super) async fn send(&self, request: Request) -> Result<Value, Failure> {
        self.store
            .send(request)
            .await
            .map_err(|refusal| refused(&refusal))
    }

    async fn get(&self, path: String) -> Result<Value, Failure> {
        self.send(Request::Get(path)).await
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Empty {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Paging {
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Status {
    slug: Option<String>,
    submission: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Submit {
    folder: String,
    slug: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Update {
    folder: String,
    slug: String,
    release_notes: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetState {
    slug: String,
    state: String,
    note: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Slug {
    slug: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Notes {
    version: String,
    notes: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct ListingUpdate {
    slug: String,
    listing: Option<Map<String, Value>>,
    release_notes: Option<Notes>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Avatar {
    file: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ratings {
    slug: String,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Comments {
    slug: String,
    sort: Option<String>,
    root: Option<String>,
    cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    slug: String,
    text: String,
    parent: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pin {
    slug: String,
    comment: String,
    pinned: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stats {
    slug: String,
    days: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Keys {
    action: Option<String>,
    key: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct Apply {
    display_name: String,
    contact: String,
    portfolio: Option<String>,
    reason: String,
}

/// Answers one call of a store tool.
pub(super) async fn call(
    caller: &Caller<'_>,
    name: &str,
    arguments: Value,
) -> Result<Value, Failure> {
    let arguments = match arguments {
        Value::Null => json!({}),
        arguments => arguments,
    };
    match name {
        DEVELOPER_ME => {
            let Empty {} = parse(arguments)?;
            caller.get(ME.to_owned()).await
        }
        PLUGIN_LIST => {
            let input: Paging = parse(arguments)?;
            caller
                .get(with_query(PLUGINS, &[("cursor", input.cursor)]))
                .await
        }
        PLUGIN_STATUS => status(caller, parse(arguments)?).await,
        PLUGIN_SUBMIT => {
            let input: Submit = parse(arguments)?;
            let slug = input.slug.map(|slug| checked_slug(&slug)).transpose()?;
            submit::send(
                caller,
                Sending {
                    folder: input.folder,
                    slug,
                    notes: None,
                    update: false,
                },
            )
            .await
        }
        PLUGIN_UPDATE => {
            let input: Update = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            let notes = input.release_notes.map(languages).transpose()?;
            submit::send(
                caller,
                Sending {
                    folder: input.folder,
                    slug: Some(slug),
                    notes,
                    update: true,
                },
            )
            .await
        }
        PLUGIN_SET_STATE => {
            let input: SetState = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            let mut body = json!({ "state": input.state });
            if let Some(note) = input.note {
                body["note"] = json!(languages(note)?);
            }
            caller
                .send(Request::Put(format!("{PLUGINS}/{slug}/state"), body))
                .await
        }
        PLUGIN_LISTING => {
            let input: Slug = parse(arguments)?;
            page(caller, &checked_slug(&input.slug)?).await
        }
        PLUGIN_LISTING_UPDATE => listing_update(caller, parse(arguments)?).await,
        DEVELOPER_PROFILE_UPDATE => profile(caller, arguments).await,
        DEVELOPER_AVATAR_UPLOAD => avatar(caller, parse(arguments)?).await,
        PLUGIN_RATINGS => {
            let input: Ratings = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            let page = caller
                .get(with_query(
                    &format!("{PLUGINS}/{slug}/ratings"),
                    &[("cursor", input.cursor)],
                ))
                .await?;
            Ok(fenced(page, Untrusted::rating))
        }
        PLUGIN_COMMENTS => {
            let input: Comments = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            if let Some(root) = &input.root {
                checked_id("root", root)?;
            }
            let page = caller
                .get(with_query(
                    &format!("{PLUGINS}/{slug}/comments"),
                    &[
                        ("sort", input.sort),
                        ("root", input.root),
                        ("cursor", input.cursor),
                    ],
                ))
                .await?;
            Ok(fenced(page, Untrusted::comment))
        }
        PLUGIN_COMMENT_REPLY => {
            let input: Reply = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            let mut body = json!({ "text": input.text });
            if let Some(parent) = input.parent {
                checked_id("parent", &parent)?;
                body["parent"] = json!(parent);
            }
            let comment = caller
                .send(Request::Post(format!("{PLUGINS}/{slug}/comments"), body))
                .await?;
            Ok(one_comment(comment))
        }
        PLUGIN_COMMENT_PIN => {
            let input: Pin = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            checked_id("comment", &input.comment)?;
            let path = format!("{PLUGINS}/{slug}/comments/{}/pin", input.comment);
            let request = if input.pinned {
                Request::PostEmpty(path)
            } else {
                Request::Delete(path)
            };
            Ok(one_comment(caller.send(request).await?))
        }
        PLUGIN_STATS => {
            let input: Stats = parse(arguments)?;
            let slug = checked_slug(&input.slug)?;
            caller
                .get(with_query(
                    &format!("{PLUGINS}/{slug}/stats"),
                    &[("days", input.days.map(|days| days.to_string()))],
                ))
                .await
        }
        DEVELOPER_KEYS => keys(caller, parse(arguments)?).await,
        _ => Err(no_tool(name)),
    }
}

/// Answers one call of applying with the store's answer about the member's application, the
/// same requests as Settings › Developer's (`developer.apply`, `developer.application`).
pub(super) async fn application(
    caller: &Caller<'_>,
    name: &str,
    arguments: Value,
) -> Result<DeveloperApplicationState, Failure> {
    let arguments = match arguments {
        Value::Null => json!({}),
        arguments => arguments,
    };
    let state = match name {
        DEVELOPER_APPLY => {
            let input: Apply = parse(arguments)?;
            let application = ApplyAsDeveloper {
                display_name: input.display_name,
                contact: input.contact,
                portfolio: input.portfolio,
                reason: input.reason,
            };
            account::apply(caller.store, application).await
        }
        DEVELOPER_APPLICATION => {
            let Empty {} = parse(arguments)?;
            account::application(caller.store).await
        }
        _ => return Err(no_tool(name)),
    };
    state.map_err(|error| Failure::from_api(&error))
}

fn no_tool(name: &str) -> Failure {
    Failure::new("not_found", format!("There is no tool named {name}."))
}

pub(super) fn parse<T: DeserializeOwned>(arguments: Value) -> Result<T, Failure> {
    serde_json::from_value(arguments).map_err(|error| {
        Failure::new(
            "invalid_arguments",
            format!("The arguments don't fit the tool's schema: {error}."),
        )
    })
}

pub(super) fn checked_slug(slug: &str) -> Result<String, Failure> {
    let slug = slug.trim();
    if cm_plugin_cli::manifest::names::is_slug(slug) {
        return Ok(slug.to_owned());
    }
    Err(Failure::new(
        "invalid_arguments",
        "slug is not a plugin's slug: 3–40 lowercase letters and digits in words joined by single \
         hyphens, as in cm-plugin.json.",
    )
    .param("field", "slug"))
}

fn checked_id(field: &str, id: &str) -> Result<(), Failure> {
    if account::is_id(id) {
        return Ok(());
    }
    Err(Failure::new(
        "invalid_arguments",
        format!("{field} is not an id the store gave: a UUID in lowercase."),
    )
    .param("field", field))
}

/// Texts by store language, none of them in a language the store does not have.
fn languages(texts: BTreeMap<String, String>) -> Result<BTreeMap<String, String>, Failure> {
    match texts
        .keys()
        .find(|language| !LANGUAGES.contains(&language.as_str()))
    {
        None => Ok(texts),
        Some(language) => Err(Failure::new(
            "invalid_arguments",
            format!("The store has no language {language}: use zh-TW, zh-CN, en or ja."),
        )),
    }
}

async fn status(caller: &Caller<'_>, input: Status) -> Result<Value, Failure> {
    match (input.slug, input.submission) {
        (Some(slug), None) => {
            let slug = checked_slug(&slug)?;
            let plugin = own_plugin(caller, &slug).await?;
            let recent = caller
                .get(with_query(SUBMISSIONS, &[("slug", Some(slug))]))
                .await?;
            let submissions: Vec<Value> = recent["items"]
                .as_array()
                .map(|items| items.iter().take(RECENT).cloned().collect())
                .unwrap_or_default();
            if plugin.is_none() && submissions.is_empty() {
                return Err(refused_with("not_found", BTreeMap::new()));
            }
            Ok(json!({ "plugin": plugin, "submissions": submissions }))
        }
        (None, Some(submission)) => {
            checked_id("submission", &submission)?;
            let submission = caller.get(format!("{SUBMISSIONS}/{submission}")).await?;
            Ok(json!({ "submission": submission }))
        }
        _ => Err(Failure::new(
            "invalid_arguments",
            "Give either slug or submission, not both.",
        )),
    }
}

/// One of the developer's published plugins as `plugin_list` shows it, `None` when it is not
/// theirs or was never published.
pub(super) async fn own_plugin(caller: &Caller<'_>, slug: &str) -> Result<Option<Value>, Failure> {
    let mut cursor = None;
    for _ in 0..MAX_PAGES {
        let page = caller
            .get(with_query(PLUGINS, &[("cursor", cursor)]))
            .await?;
        let found = page["items"]
            .as_array()
            .and_then(|items| items.iter().find(|item| item["slug"] == slug))
            .cloned();
        if found.is_some() {
            return Ok(found);
        }
        match page["next"].as_str() {
            Some(next) if !next.is_empty() => cursor = Some(next.to_owned()),
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// The store page and the published versions, as `plugin_listing` answers.
async fn page(caller: &Caller<'_>, slug: &str) -> Result<Value, Failure> {
    let listing = caller.get(format!("{PLUGINS}/{slug}/listing")).await?;
    let versions = caller.get(format!("{PLUGINS}/{slug}/versions")).await?;
    Ok(json!({ "listing": listing, "versions": versions["items"] }))
}

async fn listing_update(caller: &Caller<'_>, input: ListingUpdate) -> Result<Value, Failure> {
    let slug = checked_slug(&input.slug)?;
    match (input.listing, input.release_notes) {
        (Some(listing), None) => {
            if let Some(language) = listing
                .keys()
                .find(|language| !LANGUAGES.contains(&language.as_str()))
            {
                return Err(Failure::new(
                    "invalid_arguments",
                    format!("The store has no language {language}: use zh-TW, zh-CN, en or ja."),
                ));
            }
            caller
                .send(Request::Patch(
                    format!("{PLUGINS}/{slug}/listing"),
                    Value::Object(listing),
                ))
                .await?;
        }
        (None, Some(notes)) => {
            if notes
                .version
                .parse::<cm_plugin_cli::manifest::Version>()
                .is_err()
            {
                return Err(
                    Failure::new("invalid_arguments", "version is not MAJOR.MINOR.PATCH.")
                        .param("field", "version"),
                );
            }
            let body = json!(languages(notes.notes)?);
            caller
                .send(Request::Put(
                    format!("{PLUGINS}/{slug}/versions/{}/notes", notes.version),
                    body,
                ))
                .await?;
        }
        _ => {
            return Err(Failure::new(
                "invalid_arguments",
                "Give either listing or releaseNotes, not both.",
            ));
        }
    }
    page(caller, &slug).await
}

/// The links, through the checks 「設定 › 開發者」 uses (`developer.updateProfile`).
async fn profile(caller: &Caller<'_>, arguments: Value) -> Result<Value, Failure> {
    let Value::Object(links) = arguments else {
        return Err(Failure::new(
            "invalid_arguments",
            "The arguments don't fit the tool's schema: an object is needed.",
        ));
    };
    let mut changes = Vec::new();
    for (name, value) in &links {
        let field = profile::LINKS.into_iter().find(|link| link == name);
        let change = match (field, value) {
            (Some(_), Value::Null) => LinkChange::Remove,
            (Some(field), Value::String(text)) => {
                profile::change(field, text).map_err(|_| bad_link(field))?
            }
            _ => {
                return Err(Failure::new(
                    "invalid_arguments",
                    format!(
                        "The arguments don't fit the tool's schema: {name} is not a link this \
                         tool takes."
                    ),
                ));
            }
        };
        changes.push((name.as_str(), change));
    }
    caller
        .send(Request::Patch(
            PROFILE.to_owned(),
            profile::links_body(&changes),
        ))
        .await
}

fn bad_link(field: &str) -> Failure {
    Failure::new(
        "invalid_request",
        format!(
            "{field} must be an https:// address on a domain name (not an IP address or \
             localhost), without a user name, password or spaces, at most 500 characters; null \
             takes it off. Nothing was sent to the store."
        ),
    )
    .param("field", field)
}

/// The picture, read through the checks 「設定 › 開發者」 uses (`developer.setAvatar`).
async fn avatar(caller: &Caller<'_>, input: Avatar) -> Result<Value, Failure> {
    let file = caller.origin.file(&input.file).await?;
    let shown = caller.origin.show(&file.to_string_lossy());
    let picture = profile::picture(&file)
        .await
        .map_err(|problem| unusable(problem, &shown))?;
    caller
        .send(Request::PutBytes {
            path: AVATAR.to_owned(),
            bytes: picture.bytes,
            content_type: picture.content_type,
        })
        .await
}

fn unusable(problem: PictureProblem, shown: &str) -> Failure {
    let (reason, message) = match problem {
        PictureProblem::Unreadable => {
            return Failure::new("not_found", format!("{shown} can't be read as a file."))
                .param("field", "file");
        }
        PictureProblem::TooLarge => (
            "tooLarge",
            format!("{shown} is larger than the 5 MB the store takes for a picture."),
        ),
        PictureProblem::NotPicture => (
            "notPicture",
            format!("{shown} is not a PNG, JPEG or WebP picture."),
        ),
        PictureProblem::TooWide => (
            "tooWide",
            format!("{shown} is larger than the 8192 × 8192 pixels the store takes."),
        ),
    };
    Failure::new("avatar_invalid", message).param("reason", reason)
}

/// A page of members' items, their words moved to `untrusted`.
fn fenced(page: Value, mut strip: impl FnMut(&mut Untrusted, Value) -> Value) -> Value {
    let mut untrusted = Untrusted::new(Writers::Members);
    let items: Vec<Value> = page["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .map(|item| strip(&mut untrusted, item))
        .collect();
    json!({ "items": items, "next": page["next"], "untrusted": untrusted.describe() })
}

fn one_comment(comment: Value) -> Value {
    let mut untrusted = Untrusted::new(Writers::Members);
    let comment = untrusted.comment(comment);
    json!({ "comment": comment, "untrusted": untrusted.describe() })
}

/// The developer's keys, or one revoked: what a key is called and does, never the key.
async fn keys(caller: &Caller<'_>, input: Keys) -> Result<Value, Failure> {
    let listed = account::keys(caller.store)
        .await
        .map_err(|error| Failure::from_api(&error))?;
    match (input.action.as_deref().unwrap_or("list"), input.key) {
        ("list", None) => Ok(json!({ "items": listed })),
        ("revoke", Some(given)) => {
            let given = given.trim();
            let found = listed
                .iter()
                .find(|key| key.id == given || key.prefix == given)
                .ok_or_else(|| {
                    Failure::new(
                        "not_found",
                        format!("The developer has no key with the id or prefix {given}."),
                    )
                })?;
            let revoked: DeveloperKey = account::revoke_key(caller.store, &found.id)
                .await
                .map_err(|error| Failure::from_api(&error))?;
            Ok(json!({ "revoked": revoked }))
        }
        ("revoke", None) => Err(Failure::new(
            "invalid_arguments",
            "Say which key to revoke in key: its id or prefix as listed.",
        )
        .param("field", "key")),
        ("list", Some(_)) => Err(Failure::new(
            "invalid_arguments",
            "key goes only with the revoke action.",
        )
        .param("field", "key")),
        (other, _) => Err(Failure::new(
            "invalid_arguments",
            format!(
                "developer_keys can list or revoke keys, not {other}: keys are made only in \
                 Claude Manager › Settings › Developer, which shows a new key once."
            ),
        )
        .param("field", "action")),
    }
}

/// The store's refusal as a sentence for Claude, its code and parameters as the store gave them.
pub(super) fn refused(refusal: &Refusal) -> Failure {
    match refusal.code.as_deref() {
        Some(code) => refused_with(code, refusal.params.clone()),
        None => Failure::from_api(&refusal.error),
    }
}

pub(super) fn refused_with(code: &str, params: BTreeMap<String, String>) -> Failure {
    let param = |name: &str| params.get(name).map(String::as_str).unwrap_or("?");
    let message = match code {
        "invalid_request" => match params.get("field") {
            Some(field) => format!(
                "The store can't take {field} as given: check it against the tool's description."
            ),
            None => "The store can't take the request as given.".to_owned(),
        },
        "store_closed" => "Claude Manager's store is not open to this member.".to_owned(),
        "not_developer" => "The member signed in to Claude Manager is not a developer at its \
                            store. They can apply in Claude Manager › Settings › Developer."
            .to_owned(),
        "developer_suspended" => "The store has suspended this developer, so nothing can be sent \
                                  or changed for now."
            .to_owned(),
        "muted" => "The store has muted this member, so they can't comment for now.".to_owned(),
        "store_suspended" => "The store has suspended this member.".to_owned(),
        "not_found" => "The developer has no such plugin, submission or version.".to_owned(),
        "comment_not_found" => "That comment is gone, deleted or hidden.".to_owned(),
        "application_pending" => {
            "An application to be a developer is waiting for the store's staff already.".to_owned()
        }
        "already_developer" => "The member is a developer already.".to_owned(),
        "slug_taken" => "Another developer's plugin has this slug: choose another one in \
                         cm-plugin.json."
            .to_owned(),
        "plugin_deleted" => {
            "The store's staff deleted the plugin with this slug, so it can't be sent again."
                .to_owned()
        }
        "conflict" if param("reason") == "published" => "The plugin is in the store already: \
                                                         send a new version with plugin_update."
            .to_owned(),
        "conflict" => format!(
            "The store was busy with this submission ({}): send the plugin again.",
            param("reason")
        ),
        "handled_by_staff" => format!(
            "The store's staff handled this plugin ({}), so this can't be changed here.",
            param("state")
        ),
        "comment_not_pinnable" => "Only a visible first-level comment can be pinned.".to_owned(),
        "source_too_large" | "chunk_too_large" => format!(
            "The plugin's source is larger than the store takes ({} bytes).",
            param("limit")
        ),
        "submission_refused" => format!(
            "The store refused the plugin: {} (at {}). Fix it and send it again; plugin_status \
             with the submission lists every problem.",
            param("reason"),
            match param("path") {
                "" => "the whole zip",
                path => path,
            }
        ),
        "rate_limited" => format!(
            "Too many requests to the store for now: try again in {} seconds.",
            param("retryAfter")
        ),
        "review_quota" => format!(
            "The developer has used today's {} reviews: try again in {} seconds.",
            param("limit"),
            param("retryAfter")
        ),
        "disk_space_low" => "The store is short of disk space: try again later.".to_owned(),
        "avatar_invalid" => "The store can't use this picture: a PNG, JPEG or WebP of at most \
                             5 MB and 8192 × 8192 pixels is needed."
            .to_owned(),
        "version_not_found" => "The plugin has no published version like this.".to_owned(),
        "too_many_keys" => format!(
            "The developer has {} keys in use already: revoke one first.",
            param("limit")
        ),
        other => format!("The store refused this ({other})."),
    };
    let mut failure = Failure::new(code, message);
    for (name, value) in &params {
        failure = failure.param(name, value);
    }
    failure
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use image::ImageFormat;

    use super::*;
    use crate::avatar::picture::tests_support::{encoded, photo_pixels, png_with_size};

    /// Answers every request with the developer's profile, and keeps what was asked.
    #[derive(Default)]
    struct Store {
        asked: Mutex<Vec<Request>>,
    }

    impl Store {
        fn asked(&self) -> Vec<Request> {
            self.asked.lock().unwrap().clone()
        }
    }

    #[async_trait::async_trait]
    impl StoreApi for Store {
        async fn send(&self, request: Request) -> Result<Value, Refusal> {
            self.asked.lock().unwrap().push(request);
            Ok(json!({"website": null, "support": null, "privacy": null, "avatar": null}))
        }
    }

    fn reason(failure: Failure, param: &str) -> Value {
        failure.answer().data["error"]["params"][param].clone()
    }

    #[tokio::test]
    async fn links_go_through_the_settings_pages_checks() {
        let store = Store::default();
        let caller = Caller {
            store: &store,
            origin: Origin::Computer,
            home: None,
        };
        for (arguments, field) in [
            (json!({"website": "http://sky.example.com/"}), "website"),
            (json!({"support": "https://127.0.0.1/help"}), "support"),
            (
                json!({"privacy": "https://me:pw@sky.example.com/"}),
                "privacy",
            ),
        ] {
            let failure = call(&caller, DEVELOPER_PROFILE_UPDATE, arguments)
                .await
                .unwrap_err();
            assert_eq!(failure.code(), "invalid_request");
            assert!(failure.message().contains("Nothing was sent"));
            assert_eq!(reason(failure, "field"), field);
        }
        let failure = call(
            &caller,
            DEVELOPER_PROFILE_UPDATE,
            json!({"avatar": "/a.png"}),
        )
        .await
        .unwrap_err();
        assert_eq!(failure.code(), "invalid_arguments");
        assert!(store.asked().is_empty());
        call(
            &caller,
            DEVELOPER_PROFILE_UPDATE,
            json!({"website": " https://Sky.example.com ", "support": null, "privacy": ""}),
        )
        .await
        .unwrap();
        assert_eq!(
            store.asked(),
            [Request::Patch(
                PROFILE.to_owned(),
                json!({"website": "https://sky.example.com/", "support": null, "privacy": null})
            )]
        );
    }

    #[tokio::test]
    async fn pictures_go_through_the_settings_pages_checks() {
        let folder = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path.to_str().unwrap().to_owned()
        };
        let pixels = photo_pixels(8, 8);
        let gif = write("moving.gif", &encoded(&pixels, ImageFormat::Gif));
        let wide = write("wide.png", &png_with_size(8193, 1));
        let png = encoded(&pixels, ImageFormat::Png);
        let picture = write("sky.png", &png);
        let store = Store::default();
        let caller = Caller {
            store: &store,
            origin: Origin::Computer,
            home: None,
        };
        for (file, why) in [(&gif, "notPicture"), (&wide, "tooWide")] {
            let failure = call(&caller, DEVELOPER_AVATAR_UPLOAD, json!({ "file": file }))
                .await
                .unwrap_err();
            assert_eq!(failure.code(), "avatar_invalid");
            assert_eq!(reason(failure, "reason"), why);
        }
        assert!(store.asked().is_empty());
        call(&caller, DEVELOPER_AVATAR_UPLOAD, json!({ "file": picture }))
            .await
            .unwrap();
        assert_eq!(
            store.asked(),
            [Request::PutBytes {
                path: AVATAR.to_owned(),
                bytes: png,
                content_type: "image/png",
            }]
        );
    }

    #[test]
    fn refusals_keep_the_stores_code_and_say_what_to_do() {
        let params = BTreeMap::from([("reason".to_owned(), "published".to_owned())]);
        let failure = refused_with("conflict", params);
        assert_eq!(failure.code(), "conflict");
        assert!(failure.message().contains("plugin_update"));
        let failure = refused_with("something_new", BTreeMap::new());
        assert!(failure.message().contains("something_new"));
    }
}
