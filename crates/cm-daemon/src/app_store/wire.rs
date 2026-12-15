//! The store's answers as the server writes them, read into the app's types
//! (`docs/app-store.md`〈伺服器的回答不可信〉). They are someone else's words: a wrong type refuses
//! an item, names and texts are checked against bounds well above the store's own and cleaned; an
//! item that fails is left out of its list. Notes, captions and the publisher's picture and links
//! are only for show: missing, of a wrong type or out of bounds, that field alone is left out.

use std::collections::BTreeMap;

use cm_model::Language;
use cm_proto::{
    PluginAbilities, PluginAbility, PluginKind, PublisherTier, StoreCategory, StoreComment,
    StoreCommentAuthor, StoreCommentState, StoreListing, StoreMember, StoreMine, StoreOwnRating,
    StorePluginPage, StorePublisher, StorePublisherPage, StoreRatingState, StoreRatingStats,
    StoreRatingSummary, StoreReview, StoreVersion,
};
use jiff::Timestamp;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::abilities::Whys;
use super::document::support;
use super::images::is_avatar_path;
use super::sentences::{self, Group, SENTENCES};
use super::text::{is_cursor, is_hidden, is_host, is_slug, is_uuid, label, lines, one_line, pick};
use crate::update::version::Version;

const MAX_NAME_CHARS: usize = 100;
const MAX_SUMMARY_CHARS: usize = 300;
const MAX_DESCRIPTION_BYTES: usize = 64 * 1024;
const MAX_PERSON_CHARS: usize = 100;
const MAX_REVIEW_CHARS: usize = 2000;
const MAX_COMMENT_CHARS: usize = 4000;
const MAX_ABILITY_CHARS: usize = 300;
const MAX_WHY_CHARS: usize = 200;
const MAX_ITEMS: usize = 100;
const MAX_SCREENSHOTS: usize = 10;
const MAX_VERSIONS: usize = 50;
const MAX_TARGETS: usize = 8;
const MAX_MAINTENANCE_NOTE_CHARS: usize = 200;
const MAX_CAPTION_CHARS: usize = 300;
const MAX_RELEASE_NOTES_CHARS: usize = 4000;
const MAX_LINK_BYTES: usize = 2048;

/// The items of a list that read; the rest are left out.
fn items<W: DeserializeOwned, T>(values: Vec<Value>, read: impl Fn(W) -> Option<T>) -> Vec<T> {
    let total = values.len();
    let read: Vec<T> = values
        .into_iter()
        .take(MAX_ITEMS)
        .filter_map(|value| serde_json::from_value::<W>(value).ok().and_then(&read))
        .collect();
    if read.len() < total {
        tracing::debug!(
            total,
            kept = read.len(),
            "left out items of the store's answer"
        );
    }
    read
}

/// Where the next page starts; one that isn't a cursor ends the list.
fn next(cursor: Option<String>) -> Option<String> {
    cursor.filter(|cursor| is_cursor(cursor))
}

fn version(text: String) -> Option<String> {
    Version::parse(&text).is_some().then_some(text)
}

fn build(build: u32) -> Option<u32> {
    (1..=i32::MAX.unsigned_abs())
        .contains(&build)
        .then_some(build)
}

fn uuid(text: String) -> Option<String> {
    is_uuid(&text).then_some(text)
}

/// A one-line text that may be empty but not longer than `max` characters once cleaned.
fn bounded(text: &str, max: usize) -> Option<String> {
    let cleaned = one_line(text, max + 1);
    (cleaned.chars().count() <= max).then_some(cleaned)
}

fn average(average: Option<f64>) -> Option<f64> {
    average.filter(|average| average.is_finite() && (0.0..=5.0).contains(average))
}

/// The categories the app knows, each once.
fn categories(values: Vec<Value>) -> Vec<StoreCategory> {
    let mut categories: Vec<StoreCategory> = Vec::new();
    for value in values.into_iter().take(MAX_ITEMS) {
        if let Ok(category) = serde_json::from_value::<StoreCategory>(value)
            && !categories.contains(&category)
        {
            categories.push(category);
        }
    }
    categories
}

fn image(path: Option<String>) -> Option<String> {
    path.filter(|path| super::images::is_image_path(path))
}

fn targets(targets: Vec<String>) -> Option<Vec<String>> {
    (targets.len() <= MAX_TARGETS && targets.iter().all(|target| target.len() <= 64))
        .then_some(targets)
}

fn person(person: WirePerson) -> Option<StoreMember> {
    Some(StoreMember {
        id: uuid(person.id)?,
        name: label(&person.name, MAX_PERSON_CHARS)?,
    })
}

/// A text per language, as `{"zh-TW": "…"}`; entries that aren't text are left out.
fn texts(value: &Value) -> BTreeMap<String, String> {
    let Some(entries) = value.as_object() else {
        return BTreeMap::new();
    };
    entries
        .iter()
        .take(MAX_ITEMS)
        .filter_map(|(language, text)| Some((language.clone(), text.as_str()?.to_owned())))
        .collect()
}

/// A one-line note of the publisher's about the maintenance, only while there is one.
fn maintenance_note(maintenance: bool, note: Option<&str>) -> Option<String> {
    note.filter(|_| maintenance)
        .and_then(|note| label(note, MAX_MAINTENANCE_NOTE_CHARS))
}

/// Release notes in `language` or the closest one written, as plain text of several lines.
pub(super) fn release_notes(notes: &Value, language: Language) -> Option<String> {
    let notes = texts(notes);
    let (_, text) = pick(&notes, language)?;
    lines(text.trim(), MAX_RELEASE_NOTES_CHARS).filter(|text| !text.is_empty())
}

/// A caption for each screenshot of `screenshots`, which stay in their order: a caption missing
/// or out of bounds is none.
fn captions(
    screenshots: Vec<String>,
    captions: &Value,
    language: Language,
) -> (Vec<String>, Vec<Option<String>>) {
    let captions = captions.as_array().map(Vec::as_slice).unwrap_or_default();
    screenshots
        .into_iter()
        .enumerate()
        .filter_map(|(at, path)| {
            let path = image(Some(path))?;
            let texts = captions.get(at).map(texts).unwrap_or_default();
            let caption =
                pick(&texts, language).and_then(|(_, text)| label(text, MAX_CAPTION_CHARS));
            Some((path, caption))
        })
        .take(MAX_SCREENSHOTS)
        .unzip()
}

/// A publisher's web address: `https:` on a domain name, without a user or password, spaces or
/// hidden characters, as `url` writes it.
pub(crate) fn publisher_link(value: &Value) -> Option<String> {
    let text = value.as_str()?;
    if text.len() > MAX_LINK_BYTES || text.chars().any(|c| c.is_whitespace() || is_hidden(c)) {
        return None;
    }
    let url = url::Url::parse(text).ok()?;
    let on_a_domain = matches!(
        url.host(),
        Some(url::Host::Domain(domain)) if domain.contains('.') && !domain.ends_with('.')
    );
    (url.scheme() == "https"
        && on_a_domain
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

#[derive(Deserialize)]
pub(super) struct WirePerson {
    id: String,
    name: String,
}

#[derive(Deserialize)]
struct WirePublisher {
    id: String,
    name: String,
    tier: PublisherTier,
}

#[derive(Deserialize)]
struct WireRatingSummary {
    count: u32,
    average: Option<f64>,
}

/// One plugin of the catalog.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireListing {
    id: String,
    slug: String,
    name: String,
    summary: String,
    icon: Option<String>,
    kind: PluginKind,
    native: bool,
    categories: Vec<Value>,
    publisher: WirePublisher,
    version: String,
    build: u32,
    min_app: String,
    targets: Vec<String>,
    size: u64,
    published_at: Timestamp,
    installs: u64,
    rating: WireRatingSummary,
    maintenance: bool,
    #[serde(default)]
    maintenance_note: Value,
    installed: bool,
}

#[derive(Deserialize)]
pub(super) struct WireCatalog {
    items: Vec<Value>,
    next: Option<String>,
    total: u32,
    featured: Vec<Value>,
}

/// The catalog's plugins, then its featured ones, and where the next page starts.
pub(super) fn catalog(
    wire: WireCatalog,
) -> (Vec<StoreListing>, Vec<StoreListing>, Option<String>, u32) {
    let listed = items(wire.items, listing);
    let featured = items(wire.featured, listing).into_iter().take(6).collect();
    (listed, featured, next(wire.next), wire.total)
}

fn listing(wire: WireListing) -> Option<StoreListing> {
    let targets = targets(wire.targets)?;
    let min_app = version(wire.min_app)?;
    Some(StoreListing {
        id: uuid(wire.id)?,
        slug: is_slug(&wire.slug).then_some(wire.slug)?,
        name: label(&wire.name, MAX_NAME_CHARS)?,
        summary: bounded(&wire.summary, MAX_SUMMARY_CHARS)?,
        icon: image(wire.icon),
        kind: wire.kind,
        native: wire.native,
        categories: categories(wire.categories),
        publisher: StorePublisher {
            id: uuid(wire.publisher.id)?,
            name: label(&wire.publisher.name, MAX_NAME_CHARS)?,
            tier: wire.publisher.tier,
        },
        version: version(wire.version)?,
        build: build(wire.build)?,
        support: support(Version::current(), &min_app, wire.native, &targets),
        min_app,
        size: wire.size,
        published_at: wire.published_at,
        installs: wire.installs,
        rating: StoreRatingSummary {
            count: wire.rating.count,
            average: average(wire.rating.average),
        },
        maintenance: wire.maintenance,
        maintenance_note: maintenance_note(wire.maintenance, wire.maintenance_note.as_str()),
        installed: wire.installed,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WirePublisherPage {
    id: String,
    name: String,
    tier: PublisherTier,
    plugins: u32,
    average: Option<f64>,
    #[serde(default)]
    avatar: Value,
    #[serde(default)]
    website: Value,
    #[serde(default)]
    support: Value,
    #[serde(default)]
    privacy: Value,
}

#[derive(Deserialize)]
pub(super) struct WireRatingStats {
    count: u32,
    average: Option<f64>,
    /// `"1"` to `"5"`: how many gave that many stars.
    stars: BTreeMap<String, u32>,
}

#[derive(Deserialize)]
struct WireAbilities {
    sees: Vec<Value>,
    does: Vec<Value>,
    connects: Vec<Value>,
}

#[derive(Deserialize)]
struct WireAbility {
    scope: Option<String>,
    host: Option<String>,
    text: BTreeMap<String, String>,
    why: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireVersion {
    version: String,
    build: u32,
    min_app: String,
    size: u64,
    published_at: Timestamp,
    #[serde(default)]
    notes: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireOwnRating {
    stars: u8,
    text: Option<String>,
    state: String,
    created_at: Timestamp,
    updated_at: Timestamp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMine {
    installed: bool,
    here: Option<String>,
    can_rate: bool,
    rating: Option<WireOwnRating>,
}

/// A plugin's page.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WirePage {
    id: String,
    slug: String,
    names: BTreeMap<String, String>,
    summaries: BTreeMap<String, String>,
    descriptions: BTreeMap<String, String>,
    icon: Option<String>,
    screenshots: Vec<String>,
    #[serde(default)]
    captions: Value,
    kind: PluginKind,
    native: bool,
    categories: Vec<Value>,
    publisher: WirePublisherPage,
    version: String,
    build: u32,
    min_app: String,
    targets: Vec<String>,
    size: u64,
    published_at: Timestamp,
    installs: u64,
    comments: u32,
    rating: WireRatingStats,
    maintenance: bool,
    #[serde(default)]
    maintenance_notes: Value,
    abilities: WireAbilities,
    versions: Vec<Value>,
    mine: WireMine,
}

impl WirePage {
    pub(super) fn id(&self) -> &str {
        &self.id
    }

    /// The name in `language` or the closest one, and which language that is.
    pub(super) fn name(&self, language: Language) -> Option<(Language, String)> {
        let (used, name) = pick(&self.names, language)?;
        Some((used, label(name, MAX_NAME_CHARS)?))
    }

    pub(super) fn icon(&self) -> Option<String> {
        image(self.icon.clone())
    }

    pub(super) fn publisher(&self) -> Option<String> {
        label(&self.publisher.name, MAX_NAME_CHARS)
    }

    /// The publisher's reasons, by scope and by host.
    pub(super) fn whys(&self) -> Whys {
        let mut whys = Whys::default();
        let listed = self.abilities.sees.iter().chain(&self.abilities.does);
        for ability in listed.filter_map(|value| WireAbility::deserialize(value).ok()) {
            if let Some(scope) = ability.scope {
                whys.scopes.insert(scope, ability.why);
            }
        }
        let connects = self.abilities.connects.iter();
        for ability in connects.filter_map(|value| WireAbility::deserialize(value).ok()) {
            if let Some(host) = ability.host {
                whys.hosts.insert(host, ability.why);
            }
        }
        whys
    }
}

/// A plugin's page in `language`, or the closest one its publisher wrote.
pub(super) fn page(wire: WirePage, language: Language) -> Option<StorePluginPage> {
    let (used, name) = wire.name(language)?;
    let summary = match pick(&wire.summaries, language) {
        Some((_, summary)) => bounded(summary, MAX_SUMMARY_CHARS)?,
        None => String::new(),
    };
    let description = pick(&wire.descriptions, language)
        .filter(|(_, text)| text.len() <= MAX_DESCRIPTION_BYTES)
        .and_then(|(_, text)| lines(text, MAX_DESCRIPTION_BYTES));
    let abilities = page_abilities(&wire.abilities, language);
    let targets = targets(wire.targets)?;
    let min_app = version(wire.min_app)?;
    let (screenshots, captions) = captions(wire.screenshots, &wire.captions, language);
    let versions = items(wire.versions, |entry: WireVersion| {
        Some(StoreVersion {
            version: version(entry.version)?,
            build: build(entry.build)?,
            min_app: version(entry.min_app)?,
            size: entry.size,
            published_at: entry.published_at,
            notes: release_notes(&entry.notes, language),
        })
    })
    .into_iter()
    .take(MAX_VERSIONS)
    .collect();
    let maintenance_notes = texts(&wire.maintenance_notes);
    let publisher = uuid(wire.publisher.id)?;
    let avatar = wire
        .publisher
        .avatar
        .as_str()
        .filter(|path| is_avatar_path(path, &publisher))
        .map(str::to_owned);
    Some(StorePluginPage {
        id: uuid(wire.id)?,
        slug: is_slug(&wire.slug).then_some(wire.slug)?,
        language: used,
        name,
        summary,
        description,
        icon: image(wire.icon),
        screenshots,
        captions,
        kind: wire.kind,
        native: wire.native,
        categories: categories(wire.categories),
        publisher: StorePublisherPage {
            id: publisher,
            name: label(&wire.publisher.name, MAX_NAME_CHARS)?,
            tier: wire.publisher.tier,
            plugins: wire.publisher.plugins,
            average: average(wire.publisher.average),
            avatar,
            website: publisher_link(&wire.publisher.website),
            support: publisher_link(&wire.publisher.support),
            privacy: publisher_link(&wire.publisher.privacy),
        },
        version: version(wire.version)?,
        build: build(wire.build)?,
        support: support(Version::current(), &min_app, wire.native, &targets),
        min_app,
        size: wire.size,
        published_at: wire.published_at,
        installs: wire.installs,
        comments: wire.comments,
        rating: stats(wire.rating),
        maintenance: wire.maintenance,
        maintenance_note: maintenance_note(
            wire.maintenance,
            pick(&maintenance_notes, language).map(|(_, note)| note),
        ),
        abilities,
        versions,
        mine: StoreMine {
            installed: wire.mine.installed,
            here: wire.mine.here.and_then(version),
            can_rate: wire.mine.can_rate,
            rating: wire.mine.rating.and_then(own_rating),
        },
    })
}

/// The store's own account of what a plugin may do, in the app's words where it knows the
/// scope and the store's otherwise: for the page only, never for installing.
fn page_abilities(wire: &WireAbilities, language: Language) -> PluginAbilities {
    let read = |values: &[Value]| -> Vec<WireAbility> {
        values
            .iter()
            .take(MAX_ITEMS)
            .filter_map(|value| WireAbility::deserialize(value).ok())
            .collect()
    };
    let why = |ability: &WireAbility| {
        pick(&ability.why, language).and_then(|(_, text)| label(text, MAX_WHY_CHARS))
    };
    let mut abilities = PluginAbilities::default();
    let listed: Vec<(Group, WireAbility)> = read(&wire.sees)
        .into_iter()
        .map(|ability| (Group::Sees, ability))
        .chain(
            read(&wire.does)
                .into_iter()
                .map(|ability| (Group::Does, ability)),
        )
        .collect();
    for sentence in &SENTENCES {
        if let Some((_, ability)) = listed
            .iter()
            .find(|(_, ability)| ability.scope.as_deref() == Some(sentence.scope))
        {
            let said = PluginAbility {
                scope: sentence.scope.to_owned(),
                host: None,
                text: sentence.text(language).to_owned(),
                why: why(ability),
            };
            match sentence.group {
                Group::Sees => abilities.sees.push(said),
                Group::Does => abilities.does.push(said),
            }
        }
    }
    for (group, ability) in &listed {
        let Some(scope) = ability.scope.as_deref() else {
            continue;
        };
        if sentences::is_known(scope) || scope.len() > 64 {
            continue;
        }
        let Some(text) =
            pick(&ability.text, language).and_then(|(_, text)| label(text, MAX_ABILITY_CHARS))
        else {
            continue;
        };
        let said = PluginAbility {
            scope: scope.to_owned(),
            host: None,
            text,
            why: why(ability),
        };
        match group {
            Group::Sees => abilities.sees.push(said),
            Group::Does => abilities.does.push(said),
        }
    }
    for ability in read(&wire.connects) {
        let Some(host) = ability.host.as_deref().filter(|host| is_host(host)) else {
            continue;
        };
        if abilities
            .connects
            .iter()
            .any(|said| said.host.as_deref() == Some(host))
        {
            continue;
        }
        abilities.connects.push(PluginAbility {
            scope: "network".to_owned(),
            host: Some(host.to_owned()),
            text: sentences::connect(host, language),
            why: why(&ability),
        });
    }
    abilities
}

pub(super) fn stats(wire: WireRatingStats) -> StoreRatingStats {
    let stars = (1..=5)
        .map(|stars| wire.stars.get(&stars.to_string()).copied().unwrap_or(0))
        .collect();
    StoreRatingStats {
        count: wire.count,
        average: average(wire.average),
        stars,
    }
}

pub(super) fn own_rating(wire: WireOwnRating) -> Option<StoreOwnRating> {
    Some(StoreOwnRating {
        stars: (1..=5).contains(&wire.stars).then_some(wire.stars)?,
        text: match wire.text {
            Some(text) => {
                Some(lines(&text, MAX_REVIEW_CHARS)?).filter(|text| !text.trim().is_empty())
            }
            None => None,
        },
        hidden: wire.state == "hidden",
        created_at: wire.created_at,
        updated_at: wire.updated_at,
    })
}

/// What `GET`, `PUT` and `DELETE …/rating` answer.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireRatingState {
    can_rate: bool,
    mine: Option<WireOwnRating>,
    rating: WireRatingStats,
}

pub(super) fn rating_state(wire: WireRatingState) -> StoreRatingState {
    StoreRatingState {
        can_rate: wire.can_rate,
        mine: wire.mine.and_then(own_rating),
        rating: stats(wire.rating),
    }
}

/// A page of a list: its items and where the next page starts.
#[derive(Deserialize)]
pub(super) struct WireList {
    items: Vec<Value>,
    next: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireReview {
    user: WirePerson,
    stars: u8,
    text: String,
    mine: bool,
    created_at: Timestamp,
    updated_at: Timestamp,
}

pub(super) fn reviews(wire: WireList) -> (Vec<StoreReview>, Option<String>) {
    let reviews = items(wire.items, |review: WireReview| {
        let text = lines(&review.text, MAX_REVIEW_CHARS)?;
        Some(StoreReview {
            user: person(review.user)?,
            stars: (1..=5).contains(&review.stars).then_some(review.stars)?,
            text: (!text.trim().is_empty()).then_some(text)?,
            mine: review.mine,
            created_at: review.created_at,
            updated_at: review.updated_at,
        })
    });
    (reviews, next(wire.next))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireAuthor {
    id: String,
    name: String,
    is_author: bool,
    stars: Option<u8>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WireComment {
    id: String,
    root: Option<String>,
    state: StoreCommentState,
    author: Option<WireAuthor>,
    text: Option<String>,
    reply_to: Option<WirePerson>,
    mine: bool,
    likes: u32,
    liked: bool,
    replies: u32,
    author_replied: bool,
    pinned: bool,
    created_at: Timestamp,
}

pub(super) fn comment(wire: WireComment) -> Option<StoreComment> {
    let (author, text) = match wire.state {
        StoreCommentState::Removed => (None, None),
        StoreCommentState::Visible | StoreCommentState::Hidden => {
            let author = wire.author?;
            let text = lines(&wire.text?, MAX_COMMENT_CHARS)?;
            let author = StoreCommentAuthor {
                id: uuid(author.id)?,
                name: label(&author.name, MAX_PERSON_CHARS)?,
                is_author: author.is_author,
                stars: author.stars.filter(|stars| (1..=5).contains(stars)),
            };
            (Some(author), Some(text))
        }
    };
    Some(StoreComment {
        id: uuid(wire.id)?,
        root: match wire.root {
            Some(root) => Some(uuid(root)?),
            None => None,
        },
        state: wire.state,
        author,
        text,
        reply_to: match wire.reply_to {
            Some(person) => Some(self::person(person)?),
            None => None,
        },
        mine: wire.mine,
        likes: wire.likes,
        liked: wire.liked,
        replies: wire.replies,
        author_replied: wire.author_replied,
        pinned: wire.pinned,
        created_at: wire.created_at,
    })
}

pub(super) fn comments(wire: WireList) -> (Vec<StoreComment>, Option<String>) {
    (items(wire.items, comment), next(wire.next))
}

#[cfg(test)]
#[path = "wire_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "wire_real_tests.rs"]
mod real_answers;
