//! The tools of `cm-plugins` and how they are grouped. The store's tools take the names, arguments
//! and answers of the store's own developer MCP, but for sending a plugin: Claude Manager packs and
//! uploads the folder itself, so there is no `plugin_submit_finish`, and a picture is a file rather
//! than a link. `developer_keys` is the app's own; the local tools are `cm plugins mcp`'s
//! (`cm_proto::dev_tools`).

use std::sync::OnceLock;

use cm_proto::dev_tools;
use serde_json::{Value, json};

/// Which part of the tools one is, for who sees it ([`super::offered`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Group {
    /// Applying to be a developer and the application's state.
    Apply,
    /// What the store keeps of a developer: plugins, submissions, store pages, comments,
    /// numbers, links and keys.
    Store,
    /// Developer mode on this computer.
    Local,
}

pub(crate) struct Listed {
    pub(crate) name: String,
    pub(crate) group: Group,
    pub(crate) definition: Value,
}

pub(crate) const DEVELOPER_ME: &str = "developer_me";
pub(crate) const PLUGIN_LIST: &str = "plugin_list";
pub(crate) const PLUGIN_STATUS: &str = "plugin_status";
pub(crate) const PLUGIN_SUBMIT: &str = "plugin_submit";
pub(crate) const PLUGIN_UPDATE: &str = "plugin_update";
pub(crate) const PLUGIN_SET_STATE: &str = "plugin_set_state";
pub(crate) const PLUGIN_LISTING: &str = "plugin_listing";
pub(crate) const PLUGIN_LISTING_UPDATE: &str = "plugin_listing_update";
pub(crate) const DEVELOPER_PROFILE_UPDATE: &str = "developer_profile_update";
pub(crate) const DEVELOPER_AVATAR_UPLOAD: &str = "developer_avatar_upload";
pub(crate) const PLUGIN_RATINGS: &str = "plugin_ratings";
pub(crate) const PLUGIN_COMMENTS: &str = "plugin_comments";
pub(crate) const PLUGIN_COMMENT_REPLY: &str = "plugin_comment_reply";
pub(crate) const PLUGIN_COMMENT_PIN: &str = "plugin_comment_pin";
pub(crate) const PLUGIN_STATS: &str = "plugin_stats";
pub(crate) const DEVELOPER_KEYS: &str = "developer_keys";
pub(crate) const DEVELOPER_APPLY: &str = "developer_apply";
pub(crate) const DEVELOPER_APPLICATION: &str = "developer_application";

/// Tools that only read, which a conversation may use without asking. Nothing that changes
/// anything is here: sending, states, store pages, links, the picture, replies, pins, keys and
/// developer mode's plugins always ask the person first.
pub(crate) const ALLOWED_WITHOUT_ASKING: [&str; 9] = [
    "mcp__cm-plugins__developer_me",
    "mcp__cm-plugins__plugin_list",
    "mcp__cm-plugins__plugin_status",
    "mcp__cm-plugins__plugin_listing",
    "mcp__cm-plugins__plugin_ratings",
    "mcp__cm-plugins__plugin_comments",
    "mcp__cm-plugins__plugin_stats",
    "mcp__cm-plugins__developer_application",
    "mcp__cm-plugins__dev_plugin_logs",
];

/// Every tool, in the order they are listed.
pub(crate) fn all() -> &'static [Listed] {
    static ALL: OnceLock<Vec<Listed>> = OnceLock::new();
    ALL.get_or_init(build)
}

pub(crate) fn group_of(name: &str) -> Option<Group> {
    all()
        .iter()
        .find(|listed| listed.name == name)
        .map(|listed| listed.group)
}

fn build() -> Vec<Listed> {
    let mut listed: Vec<Listed> = store()
        .into_iter()
        .map(|definition| listed(Group::Store, definition))
        .collect();
    listed.extend(
        dev_tools::local_tool_definitions()
            .into_iter()
            .map(|definition| self::listed(Group::Local, definition)),
    );
    listed.extend(
        apply()
            .into_iter()
            .map(|definition| self::listed(Group::Apply, definition)),
    );
    listed
}

fn listed(group: Group, definition: Value) -> Listed {
    Listed {
        name: definition["name"].as_str().unwrap_or_default().to_owned(),
        group,
        definition,
    }
}

fn tool(name: &str, title: &str, description: &str, input: Value, read_only: bool) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": input,
        "annotations": {
            "title": title,
            "readOnlyHint": read_only,
            "destructiveHint": false,
            "idempotentHint": read_only,
            "openWorldHint": false,
        },
    })
}

fn empty() -> Value {
    json!({ "type": "object", "properties": {}, "additionalProperties": false })
}

fn slug() -> Value {
    json!({ "type": "string", "description": "The plugin's slug, as in cm-plugin.json." })
}

fn cursor() -> Value {
    json!({ "type": "string", "description": "The `next` of the page before; leave out for the first page." })
}

fn folder() -> Value {
    json!({
        "type": "string",
        "description": "The plugin's folder (cm-plugin.json at its root), a whole path in this Linux inside a folder the account shares with the computer.",
    })
}

/// Texts by store language.
fn languages(description: &str) -> Value {
    json!({
        "type": "object",
        "description": description,
        "properties": {
            "zh-TW": { "type": "string" },
            "zh-CN": { "type": "string" },
            "en": { "type": "string" },
            "ja": { "type": "string" },
        },
        "additionalProperties": false,
    })
}

fn store() -> Vec<Value> {
    vec![
        tool(
            DEVELOPER_ME,
            "Who I am",
            "The developer signed in to Claude Manager: name, tier (their badge), state (active \
             or suspended), quotas (sourceBytes, packageBytes, reviewsPerDay — null is no limit — \
             and uploadsAtOnce), profile (website, support, privacy, avatar) and createdAt.",
            empty(),
            true,
        ),
        tool(
            PLUGIN_LIST,
            "My plugins",
            "The developer's published plugins, the newest first, 50 a page: slug, names, state \
             (listed or maintenance, the developer's choice), maintenanceNotes, adminState and \
             adminReason (staff's decision, which overrides state unless it is ok), version (null \
             once withdrawn), installs, rating and comments. A plugin never published yet is not \
             here: see plugin_status with its slug.",
            json!({
                "type": "object",
                "properties": { "cursor": cursor() },
                "additionalProperties": false,
            }),
            true,
        ),
        tool(
            PLUGIN_STATUS,
            "Plugin and review status",
            "Give a slug or a submission id, not both. With slug: {plugin, submissions}, the \
             plugin as plugin_list shows it (null if never published) and its 5 newest \
             submissions. With submission: {submission}. A submission's state goes uploading → \
             queued → fetched → reviewing → approved → published, or ends refused (problems lists \
             what to fix), rejected (review.reasons and review.findings say why) or failed (the \
             build failed). Reviews are done by AI and can take a while.",
            json!({
                "type": "object",
                "properties": {
                    "slug": slug(),
                    "submission": { "type": "string", "format": "uuid", "description": "A submission's id." },
                },
                "additionalProperties": false,
            }),
            true,
        ),
        tool(
            PLUGIN_SUBMIT,
            "Send a new plugin",
            "Sends a plugin that is not in the store yet for review. Claude Manager packs \
             `folder` as `cm-plugin source` does (without target/, node_modules/, .git/ and \
             hidden files; it refuses the home folder, system folders, links that lead outside \
             and files that look like secrets, such as .env, *.pem, *.key, SSH keys, .npmrc and \
             .netrc, naming each), uploads it as the developer signed in and sends it for review. \
             Answers {submission, source}: the submission (state queued) as plugin_status shows \
             it, and the zip's size, sha256 and what was left out. A refusal is \
             submission_refused with params.reason and params.path, or the problems packing \
             found: fix them and send again. `slug`, if given, must be the one in cm-plugin.json. \
             For a plugin already in the store use plugin_update.",
            json!({
                "type": "object",
                "properties": { "folder": folder(), "slug": slug() },
                "required": ["folder"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            PLUGIN_UPDATE,
            "Send a new version",
            "Sends a new version of one of the developer's plugins in the store for review, \
             packed and uploaded from `folder` as plugin_submit does; its version in \
             cm-plugin.json must be higher than every one published. releaseNotes, by language, \
             become the version's notes members read (plain text with line breaks, at most 2000 \
             characters each; they can be changed later with plugin_listing_update). Answers \
             {submission, source} like plugin_submit.",
            json!({
                "type": "object",
                "properties": {
                    "folder": folder(),
                    "slug": slug(),
                    "releaseNotes": languages("What this version changes, by language."),
                },
                "required": ["folder", "slug"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            PLUGIN_SET_STATE,
            "List or pause a plugin",
            "maintenance: members who have the plugin keep using and updating it, nobody new can \
             install it; `note` is one line per language (at most 80 characters) shown on its \
             card and page, replaced every time. listed: back in the store, the note cleared. \
             Staff's decisions cannot be changed here (handled_by_staff). Answers the plugin as \
             plugin_list shows it.",
            json!({
                "type": "object",
                "properties": {
                    "slug": slug(),
                    "state": { "type": "string", "enum": ["listed", "maintenance"] },
                    "note": languages("Only with maintenance: why, by language."),
                },
                "required": ["slug", "state"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            PLUGIN_LISTING,
            "Store page",
            "{listing, versions}: the store page's texts by language (name, summary, description \
             in Markdown, captions of the current version's screenshots by path) and the \
             published versions, the highest first, each with its release notes by language.",
            json!({
                "type": "object",
                "properties": { "slug": slug() },
                "required": ["slug"],
                "additionalProperties": false,
            }),
            true,
        ),
        listing_update(),
        profile_update(),
        tool(
            DEVELOPER_AVATAR_UPLOAD,
            "Change my picture",
            "Sets the developer's picture from a PNG, JPEG or WebP file of at most 5 MB. The \
             store crops it to a square, scales it to 256 × 256 and answers the profile.",
            json!({
                "type": "object",
                "properties": {
                    "file": {
                        "type": "string",
                        "description": "The picture, a whole path in this Linux inside a folder the account shares with the computer.",
                    },
                },
                "required": ["file"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            PLUGIN_RATINGS,
            "Ratings",
            "The ratings with words on one of the developer's plugins, the newest first: each \
             item's user.id, stars, mine, createdAt and updatedAt; the words are in \
             untrusted.texts and the names in untrusted.names, by member id.",
            json!({
                "type": "object",
                "properties": { "slug": slug(), "cursor": cursor() },
                "required": ["slug"],
                "additionalProperties": false,
            }),
            true,
        ),
        tool(
            PLUGIN_COMMENTS,
            "Comments",
            "The comments on one of the developer's plugins, as members see them: first-level \
             comments (the pinned one first, then by sort: hot or new), or with root a comment's \
             replies. Items carry id, root, state, author (id, isAuthor, stars), replyTo, likes, \
             replies, authorReplied, pinned and createdAt; texts are in untrusted.texts by \
             comment id, names in untrusted.names by member id.",
            json!({
                "type": "object",
                "properties": {
                    "slug": slug(),
                    "sort": { "type": "string", "enum": ["hot", "new"] },
                    "root": { "type": "string", "format": "uuid", "description": "A first-level comment's id, for its replies." },
                    "cursor": cursor(),
                },
                "required": ["slug"],
                "additionalProperties": false,
            }),
            true,
        ),
        tool(
            PLUGIN_COMMENT_REPLY,
            "Comment as the author",
            "Writes a first-level comment on one of the developer's plugins, or with parent a \
             reply, under the developer's name and marked as the plugin's author. Plain text, \
             at most 1000 characters; the same limits as members' comments. A muted or \
             suspended member gets muted or store_suspended. Answers {comment, untrusted}.",
            json!({
                "type": "object",
                "properties": {
                    "slug": slug(),
                    "text": { "type": "string", "description": "What to say, 1–1000 characters." },
                    "parent": { "type": "string", "format": "uuid", "description": "The comment this answers." },
                },
                "required": ["slug", "text"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            PLUGIN_COMMENT_PIN,
            "Pin a comment",
            "pinned true: pins a visible first-level comment on top of the plugin's comments, \
             taking the pin off the one before (a plugin has one). pinned false: takes it off. \
             Replies cannot be pinned (comment_not_pinnable). Answers {comment, untrusted}.",
            json!({
                "type": "object",
                "properties": {
                    "slug": slug(),
                    "comment": { "type": "string", "format": "uuid" },
                    "pinned": { "type": "boolean" },
                },
                "required": ["slug", "comment", "pinned"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            PLUGIN_STATS,
            "Plugin numbers",
            "One of the developer's plugins by UTC+8 calendar day, up to yesterday: installs \
             (members who ever installed it), computers (that have it now), versions (computers \
             by the version they last reported) and points (per day: added, removed, computers \
             at the day's end, installs from the daily snapshot; all null before it was \
             published). `active` and `errors` are always null: the app does not report them yet.",
            json!({
                "type": "object",
                "properties": {
                    "slug": slug(),
                    "days": { "type": "integer", "enum": [7, 30, 90], "description": "30 when left out." },
                },
                "required": ["slug"],
                "additionalProperties": false,
            }),
            true,
        ),
        tool(
            DEVELOPER_KEYS,
            "My developer keys",
            "The developer's keys for Claude Code outside the app, the newest first, revoked and \
             expired ones too: name, prefix, scopes, expiresAt, state, createdAt, lastUsedAt and \
             lastUsedIp. With action revoke and key (its id or prefix) it revokes that key at \
             once. A key itself is never shown here: keys are made only in Claude Manager › \
             Settings › Developer, which shows a new key once.",
            json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string", "enum": ["list", "revoke"], "description": "list when left out." },
                    "key": { "type": "string", "description": "With revoke: the key's id, or its prefix (cmdk_…) as listed." },
                },
                "additionalProperties": false,
            }),
            false,
        ),
    ]
}

fn listing_update() -> Value {
    let texts = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string", "description": "One line, 1–40 characters." },
            "summary": { "type": "string", "description": "One line, 1–80 characters." },
            "description": { "type": ["string", "null"], "description": "Markdown, at most 64 KiB; null takes it off." },
            "captions": {
                "type": "object",
                "description": "Screenshot path of the current version → caption (one line, 1–120 characters); null takes one off; others stay.",
                "additionalProperties": { "type": ["string", "null"] },
            },
        },
        "additionalProperties": false,
    });
    tool(
        PLUGIN_LISTING_UPDATE,
        "Change the store page",
        "Give `listing` or `releaseNotes`, not both. listing: by language, the texts to change; \
         what is left out stays. The icon and screenshots come from the package and cannot change \
         here. releaseNotes: one published version's notes by language, replacing the ones it had \
         ({} clears them); plain text with line breaks, at most 2000 characters per language. \
         Answers the store page as plugin_listing does.",
        json!({
            "type": "object",
            "properties": {
                "slug": slug(),
                "listing": {
                    "type": "object",
                    "properties": { "zh-TW": texts.clone(), "zh-CN": texts.clone(), "en": texts.clone(), "ja": texts },
                    "additionalProperties": false,
                },
                "releaseNotes": {
                    "type": "object",
                    "properties": {
                        "version": { "type": "string", "description": "MAJOR.MINOR.PATCH of a published version." },
                        "notes": languages("The notes by language."),
                    },
                    "required": ["version", "notes"],
                    "additionalProperties": false,
                },
            },
            "required": ["slug"],
            "additionalProperties": false,
        }),
        false,
    )
}

fn profile_update() -> Value {
    let link = |what: &str| {
        json!({
            "type": ["string", "null"],
            "description": format!("The {what}: an https:// address on a domain name, at most 500 characters; null takes it off."),
        })
    };
    tool(
        DEVELOPER_PROFILE_UPDATE,
        "Change my links",
        "Sets the links shown by the developer's name on the store's plugin pages. A link left \
         out stays as it is. Answers the profile (website, support, privacy, avatar) with the \
         links as stored.",
        json!({
            "type": "object",
            "properties": {
                "website": link("website"),
                "support": link("support page"),
                "privacy": link("privacy policy"),
            },
            "additionalProperties": false,
        }),
        false,
    )
}

/// Applying to be a developer: a member who is not one has these two alone, in every
/// conversation, so they say little.
fn apply() -> Vec<Value> {
    vec![
        tool(
            DEVELOPER_APPLY,
            "Apply to be a developer",
            "Sends the member's application to be a developer at Claude Manager's store. \
             displayName (one line, 1–40 characters) is shown with their plugins; contact (one \
             line, 1–200) is seen during the review and never public; portfolio (one line, up to \
             500) is optional; reason (1–2000) says what they want to make. AI reviews it.",
            json!({
                "type": "object",
                "properties": {
                    "displayName": { "type": "string" },
                    "contact": { "type": "string" },
                    "portfolio": { "type": "string" },
                    "reason": { "type": "string" },
                },
                "required": ["displayName", "contact", "reason"],
                "additionalProperties": false,
            }),
            false,
        ),
        tool(
            DEVELOPER_APPLICATION,
            "My application",
            "The member's latest application to be a developer (pending, approved, or rejected \
             with the review's note) and, once approved, the developer they are.",
            empty(),
            true,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use cm_proto::dev_tools::DEV_PLUGIN_LOGS;

    use super::*;

    #[test]
    fn every_tool_is_listed_once_and_only_readers_go_unasked() {
        let names: Vec<&str> = all().iter().map(|listed| listed.name.as_str()).collect();
        let unique: HashSet<&str> = names.iter().copied().collect();
        assert_eq!(unique.len(), names.len());
        assert_eq!(names.len(), 16 + 6 + 2);
        assert!(!names.contains(&"plugin_submit_finish"));
        for rule in ALLOWED_WITHOUT_ASKING {
            let name = rule.strip_prefix("mcp__cm-plugins__").unwrap();
            let listed = all().iter().find(|listed| listed.name == name).unwrap();
            assert_eq!(
                listed.definition["annotations"]["readOnlyHint"], true,
                "{name}"
            );
        }
        for listed in all() {
            let rule = format!("mcp__cm-plugins__{}", listed.name);
            let is_reader = listed.definition["annotations"]["readOnlyHint"] == true;
            assert_eq!(
                ALLOWED_WITHOUT_ASKING.contains(&rule.as_str()),
                is_reader,
                "{}",
                listed.name
            );
            assert_eq!(
                listed.definition["inputSchema"]["additionalProperties"], false,
                "{}",
                listed.name
            );
        }
        assert_eq!(group_of(DEV_PLUGIN_LOGS), Some(Group::Local));
        assert_eq!(group_of(DEVELOPER_APPLY), Some(Group::Apply));
        assert_eq!(group_of("plugin_submit_finish"), None);
    }
}
