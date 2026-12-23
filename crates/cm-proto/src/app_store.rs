//! The plugin store as the app shows it (`store.*`, `docs/app-store.md`). Everything in the store
//! needs the person's sign-in, so the window never asks the server itself: the daemon does, as
//! the signed-in person, checks every answer and hands on only what passed.

use cm_model::Language;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::plugin::{PluginAbilities, PluginKind, PluginSupport, PublisherTier};

/// The most characters a catalog search takes.
pub const MAX_STORE_QUERY_CHARS: usize = 100;
/// The most characters of a comment or reply, once the server tidied it.
pub const MAX_STORE_COMMENT_CHARS: usize = 1000;
/// The most characters of the text of a rating.
pub const MAX_STORE_RATING_CHARS: usize = 500;
/// The most characters of what a person adds to a report.
pub const MAX_STORE_REPORT_CHARS: usize = 1000;
/// The largest icon or screenshot `store.image` hands on.
pub const MAX_STORE_IMAGE_BYTES: u64 = 10 * 1024 * 1024;

/// `store.status` and the `store.changed` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreStatus {
    /// Whether the app shows the store. While the server can't be reached this is its last
    /// answer; `false` while nobody is signed in or before the server ever answered.
    pub open: bool,
    /// Whether `open` is the server's answer for whoever is signed in, rather than what stands
    /// until it gives one: only then may the app say that the store is not open to them.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_answered: bool,
    /// Whether this build can check the store's packages. A build made for a server whose
    /// store key it does not carry installs nothing: installing answers `unavailable`.
    pub installable: bool,
}

/// One of the store's categories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StoreCategory {
    Productivity,
    Chat,
    Accounts,
    Network,
    #[serde(rename = "developer-tools")]
    DeveloperTools,
    Data,
    Appearance,
    Collaboration,
}

/// How the catalog lists its plugins. Featured plugins and the total stay the same.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StoreCatalogSort {
    /// Most installed first.
    #[default]
    Popular,
    /// First listed most recently first.
    New,
    /// Rated ones first, best average first, then most rated; unrated ones last.
    Rating,
}

/// `store.catalog`. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreCatalogQuery {
    /// Words that must each appear in the slug, the publisher's name, or a name or summary in
    /// any language; at most [`MAX_STORE_QUERY_CHARS`] characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub q: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub category: Option<StoreCategory>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<PluginKind>,
    /// A publisher's `id`: only their plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub publisher: Option<String>,
    /// `popular` when left out. Another order starts again from the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub sort: Option<StoreCatalogSort>,
    /// The next page, as the one before gave it (`next`) with the same other fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cursor: Option<String>,
    /// The language of names and summaries; the app's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub language: Option<Language>,
}

/// A page of the catalog, in the order asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreCatalog {
    /// The language the names and summaries are in.
    pub language: Language,
    pub items: Vec<StoreListing>,
    /// The cursor of the next page; `None` on the last. A plugin may come again on a later page
    /// when it moved meanwhile: keep the first by `slug`.
    pub next: Option<String>,
    /// How many plugins match, on every page.
    pub total: u32,
    /// Picked by the store, at most 6, also among `items`; only on the first page of a catalog
    /// asked for without any field.
    pub featured: Vec<StoreListing>,
}

/// A plugin in the catalog, as its current version describes it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreListing {
    /// Its id in the store.
    pub id: String,
    pub slug: String,
    pub name: String,
    pub summary: String,
    /// Its icon, for `store.image`; `None` without one.
    pub icon: Option<String>,
    pub kind: PluginKind,
    /// A program of its own for this kind of computer rather than WebAssembly; only official
    /// publishers have them.
    pub native: bool,
    pub categories: Vec<StoreCategory>,
    pub publisher: StorePublisher,
    pub version: String,
    pub build: u32,
    /// The oldest app version it runs on.
    pub min_app: String,
    /// Whether it runs here, as the store describes it; the signed package decides at install.
    pub support: PluginSupport,
    /// Bytes of its package.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    pub published_at: Timestamp,
    /// People who ever installed it.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub installs: u64,
    pub rating: StoreRatingSummary,
    /// Its publisher is working on it: only people who have it installed get its package.
    pub maintenance: bool,
    /// What its publisher says about the maintenance, one line in place of the summary; `None`
    /// without one or out of maintenance. Their own words: plain text only.
    pub maintenance_note: Option<String>,
    /// The server heard that this computer installed it. Only for show: `plugin.list` says
    /// what is installed.
    pub installed: bool,
}

/// Who publishes a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StorePublisher {
    /// For `store.catalog`'s `publisher`.
    pub id: String,
    pub name: String,
    pub tier: PublisherTier,
}

/// How people rated a plugin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreRatingSummary {
    pub count: u32,
    /// From 1 to 5, two decimals; `None` before anyone rated it.
    pub average: Option<f64>,
}

/// `store.plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StorePluginQuery {
    pub slug: String,
    /// The language of its texts; the app's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub language: Option<Language>,
}

/// A plugin's page in the store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StorePluginPage {
    pub id: String,
    pub slug: String,
    /// The language its texts are in: the one asked for, else the closest the publisher wrote
    /// (Traditional and Simplified Chinese stand in for each other), else English.
    pub language: Language,
    pub name: String,
    pub summary: String,
    /// Markdown the publisher wrote; `None` when they wrote none. Shown without running its
    /// HTML or loading its remote images.
    pub description: Option<String>,
    /// For `store.image`.
    pub icon: Option<String>,
    /// For `store.image`, in order.
    pub screenshots: Vec<String>,
    /// One for each of `screenshots`, in the same order: what its publisher says it shows, one
    /// line in the closest language they wrote; `None` for a screenshot without one.
    pub captions: Vec<Option<String>>,
    pub kind: PluginKind,
    pub native: bool,
    pub categories: Vec<StoreCategory>,
    pub publisher: StorePublisherPage,
    pub version: String,
    pub build: u32,
    pub min_app: String,
    pub support: PluginSupport,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    pub published_at: Timestamp,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub installs: u64,
    /// Comments and replies.
    pub comments: u32,
    pub rating: StoreRatingStats,
    pub maintenance: bool,
    /// What its publisher says about the maintenance, in the closest language they wrote;
    /// `None` without one or out of maintenance.
    pub maintenance_note: Option<String>,
    /// What it may do, as the store tells it. The install panel shows `plugin.preview`'s
    /// instead, made from the signed package.
    pub abilities: PluginAbilities,
    /// Newest first, at most 50.
    pub versions: Vec<StoreVersion>,
    pub mine: StoreMine,
}

/// The publisher on a plugin's page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StorePublisherPage {
    pub id: String,
    pub name: String,
    pub tier: PublisherTier,
    /// Their plugins in the store now.
    pub plugins: u32,
    /// The average of every rating of those plugins; `None` without any.
    pub average: Option<f64>,
    /// Their picture, for `store.image`; `None` without one.
    pub avatar: Option<String>,
    /// Their website: an `https:` address on a domain, to open in the browser; `None` when they
    /// gave none. The same goes for `support` and `privacy`.
    pub website: Option<String>,
    /// Their support page.
    pub support: Option<String>,
    /// Their privacy policy.
    pub privacy: Option<String>,
}

/// How people rated a plugin, with how many gave each number of stars.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreRatingStats {
    pub count: u32,
    pub average: Option<f64>,
    /// Five counts: how many gave one star, two stars, and so on.
    pub stars: Vec<u32>,
}

/// A version in a plugin's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreVersion {
    pub version: String,
    pub build: u32,
    pub min_app: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
    pub published_at: Timestamp,
    /// What changed, as its publisher wrote it: plain text that may hold line breaks, in the
    /// closest language they wrote; `None` without any.
    pub notes: Option<String>,
}

/// `store.releaseNotes`: a version's release notes, for the update panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreReleaseNotesQuery {
    pub slug: String,
    /// `MAJOR.MINOR.PATCH`, such as the version an update brings.
    pub version: String,
    /// The language to pick; the app's when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub language: Option<Language>,
}

/// What changed in a version, as the store gives it with the version's package. Only for show:
/// it is not in the signed document, and its publisher may still change it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreReleaseNotes {
    pub version: String,
    /// Plain text that may hold line breaks, in the closest language its publisher wrote;
    /// `None` when they wrote none.
    pub notes: Option<String>,
}

/// The signed-in person and a plugin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreMine {
    /// On any of their computers, as the server heard.
    pub installed: bool,
    /// The version this computer last reported; for show only.
    pub here: Option<String>,
    pub can_rate: bool,
    pub rating: Option<StoreOwnRating>,
}

/// `store.image`: a path a catalog or page gave, an icon, a screenshot or a publisher's avatar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreImageQuery {
    pub path: String,
}

/// A picture to show: a PNG, SVG, JPEG or WebP file of at most [`MAX_STORE_IMAGE_BYTES`].
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginImage {
    /// A `data:` URL. Show it with `<img>` only: an SVG may hold scripts.
    pub data_url: String,
}

impl std::fmt::Debug for PluginImage {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PluginImage")
            .field("encoded_bytes", &self.data_url.len())
            .finish()
    }
}

/// A plugin, by its slug.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreSlug {
    pub slug: String,
}

/// `store.setRating`: replaces the person's rating whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetStoreRating {
    pub slug: String,
    /// 1 to 5.
    pub stars: u8,
    /// At most [`MAX_STORE_RATING_CHARS`] characters; left out, the rating has only stars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
}

/// The person's rating of a plugin and everyone's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreRatingState {
    /// They installed it on some computer once.
    pub can_rate: bool,
    pub mine: Option<StoreOwnRating>,
    pub rating: StoreRatingStats,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreOwnRating {
    pub stars: u8,
    pub text: Option<String>,
    /// Hidden by Claude Manager: nobody else sees it and it doesn't count, even rewritten.
    pub hidden: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// `store.ratings`: the ratings with text, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreRatingsQuery {
    pub slug: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreReviewPage {
    /// One may come again on a later page: keep the first by `user.id`.
    pub items: Vec<StoreReview>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreReview {
    pub user: StoreMember,
    pub stars: u8,
    pub text: String,
    /// The signed-in person wrote it.
    pub mine: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// A member as others see them: a name, never an email. Their picture can't be had; show the
/// first character of the name instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreMember {
    pub id: String,
    pub name: String,
}

/// How comments come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StoreCommentSort {
    /// Most liked first, then newest.
    Hot,
    /// Newest first.
    New,
}

/// `store.comments`: a plugin's comments, or the replies under one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreCommentsQuery {
    pub slug: String,
    /// `hot` when left out; replies always come oldest first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub sort: Option<StoreCommentSort>,
    /// A comment's `id`: its replies instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub root: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreCommentPage {
    /// The publisher's pinned comment comes first on the first page of comments, whatever the
    /// order. One may come again on a later page: keep the first by `id`.
    pub items: Vec<StoreComment>,
    pub next: Option<String>,
}

/// A comment, or a reply under one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreComment {
    pub id: String,
    /// The comment a reply is under; `None` for a comment.
    pub root: Option<String>,
    pub state: StoreCommentState,
    /// `None` when `removed`.
    pub author: Option<StoreCommentAuthor>,
    /// Plain text, never markup; `None` when `removed`.
    pub text: Option<String>,
    /// Whom a reply to a reply answers.
    pub reply_to: Option<StoreMember>,
    /// The signed-in person wrote it.
    pub mine: bool,
    pub likes: u32,
    pub liked: bool,
    /// Replies under it that can be seen.
    pub replies: u32,
    /// The publisher is among them.
    pub author_replied: bool,
    pub pinned: bool,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StoreCommentState {
    Visible,
    /// Hidden by Claude Manager; only its author gets it, to show that it is hidden.
    Hidden,
    /// A comment deleted or hidden with replies under it, kept for their place.
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreCommentAuthor {
    pub id: String,
    /// The publisher's name when `isAuthor`.
    pub name: String,
    /// The plugin's publisher wrote it.
    pub is_author: bool,
    /// The stars its writer gave the plugin; `None` without a rating that counts.
    pub stars: Option<u8>,
}

/// `store.addComment`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddStoreComment {
    pub slug: String,
    /// 1 to [`MAX_STORE_COMMENT_CHARS`] characters, as plain text.
    pub text: String,
    /// The comment or reply it answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub parent: Option<String>,
}

/// A comment, by its `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StoreCommentTarget {
    pub comment: String,
}

/// `store.likeComment`: likes a comment, or takes the like back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LikeStoreComment {
    pub comment: String,
    pub liked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreCommentLikes {
    pub likes: u32,
    pub liked: bool,
}

/// `store.report`: tells Claude Manager about a plugin, a comment, a rating or a member.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReportToStore {
    pub target: StoreReportTarget,
    pub reason: StoreReportReason,
    /// At most [`MAX_STORE_REPORT_CHARS`] characters; ask for it with `other`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", tag = "kind", deny_unknown_fields)]
pub enum StoreReportTarget {
    Plugin {
        slug: String,
    },
    /// A comment or reply.
    Comment {
        id: String,
    },
    /// A member's rating of a plugin: `user` is the rating's `user.id`.
    Rating {
        slug: String,
        user: String,
    },
    User {
        id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum StoreReportReason {
    /// Steals data, does damage, or pretends to be someone else.
    Malicious,
    /// Insults, harassment or hate.
    Abuse,
    /// Takes someone's work, trademark or privacy.
    Infringement,
    /// Untrue, or not what it says it is.
    Misleading,
    /// Ads or flooding.
    Spam,
    Other,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn queries_take_only_what_they_know() {
        let query: StoreCatalogQuery = serde_json::from_value(json!({})).unwrap();
        assert_eq!(query, StoreCatalogQuery::default());
        let query: StoreCatalogQuery = serde_json::from_value(json!({
            "q": "weather", "category": "developer-tools", "kind": "account", "language": "zh-TW"
        }))
        .unwrap();
        assert_eq!(query.category, Some(StoreCategory::DeveloperTools));
        assert_eq!(query.kind, Some(PluginKind::Account));
        assert_eq!(query.language, Some(Language::ZhTw));
        assert!(serde_json::from_value::<StoreCatalogQuery>(json!({"lang": "en"})).is_err());
        assert!(
            serde_json::from_value::<SetStoreRating>(json!({"slug": "a", "stars": 6.5})).is_err()
        );
    }

    #[test]
    fn report_targets_carry_their_kind() {
        let report: ReportToStore = serde_json::from_value(json!({
            "target": {"kind": "rating", "slug": "weather-helper", "user": "u"},
            "reason": "misleading"
        }))
        .unwrap();
        assert_eq!(
            report.target,
            StoreReportTarget::Rating {
                slug: "weather-helper".into(),
                user: "u".into()
            }
        );
        assert_eq!(
            serde_json::to_value(&report).unwrap(),
            json!({"target": {"kind": "rating", "slug": "weather-helper", "user": "u"}, "reason": "misleading"})
        );
        assert!(
            serde_json::from_value::<ReportToStore>(json!({
                "target": {"kind": "plugin", "slug": "a", "extra": 1}, "reason": "spam"
            }))
            .is_err()
        );
    }

    #[test]
    fn images_never_print_their_bytes() {
        let image = PluginImage {
            data_url: "data:image/png;base64,AAAA".into(),
        };
        assert_eq!(format!("{image:?}"), "PluginImage { encoded_bytes: 26 }");
    }
}
