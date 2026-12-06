//! What a conversation is called wherever a phone sees it beside its account's list:
//! `chat.list`, `chat.listChanged` and notifications give it the title of its row in the list
//! (the computer's sidebar's rules, `build.rs`), the person's own name above all, and the
//! runner's own only for one the list does not hold yet. What titles are made of is read apart
//! from the lists' and the app's windows' own reads: again only when conversations came, went or
//! read otherwise, the person named one or the accounts' own folders changed (never for what a
//! conversation is doing), at most every [`limits::LIST_EVENT_INTERVAL`], and every
//! [`READ_AGAIN`] while a phone asks; when a title changed, the live conversations it names are
//! told again.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_chat_proto::{ChatListEntry, ChatListPage, InstanceId};
use cm_proto::IndexedConversation;
use cm_remote::api::limits;
use cm_remote::api::list_rules::{TitlePlace, TitleSources, TitleWords, row_title};
use cm_remote::fit_text;
use tokio::sync::broadcast;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::build::{TITLE_BYTES, is_here, place_of, sources_of};
use super::words::Language;
use super::{Lists, TitleParts};

/// Longest `chat.list` or a notification waits for the titles of an account read just then.
const PAGE_WAIT: Duration = Duration::from_secs(2);
/// An account's titles nobody asked for since are forgotten.
const FORGET_AFTER: Duration = Duration::from_secs(10 * 60);
/// Titles are read again this often while asked for, which also keeps the index of them current.
const READ_AGAIN: Duration = Duration::from_secs(60);

/// What a conversation of an account's list is called by, in no language yet.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Naming {
    custom: Option<String>,
    claude: Option<(String, bool)>,
    given: Option<String>,
    said: Option<String>,
    was_pasted: bool,
    place: Place,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    Worktree(String),
    ThisComputer,
    Folder(String),
}

impl Naming {
    fn of(indexed: &IndexedConversation, custom: Option<&str>, is_here: bool) -> Self {
        let sources = sources_of(indexed, custom);
        Self {
            custom: sources.custom.map(str::to_owned),
            claude: sources
                .claude
                .map(|(title, is_custom)| (title.to_owned(), is_custom)),
            given: sources.given.map(str::to_owned),
            said: sources.said.map(str::to_owned),
            was_pasted: sources.was_pasted,
            place: match place_of(indexed, is_here) {
                TitlePlace::Worktree(name) => Place::Worktree(name.to_owned()),
                TitlePlace::ThisComputer => Place::ThisComputer,
                TitlePlace::Folder(path) => Place::Folder(path.to_owned()),
            },
        }
    }

    fn title(&self, words: TitleWords<'_>) -> String {
        let sources = TitleSources {
            custom: self.custom.as_deref(),
            claude: self
                .claude
                .as_ref()
                .map(|(title, is_custom)| (title.as_str(), *is_custom)),
            given: self.given.as_deref(),
            said: self.said.as_deref(),
            was_pasted: self.was_pasted,
        };
        let place = match &self.place {
            Place::Worktree(name) => TitlePlace::Worktree(name),
            Place::ThisComputer => TitlePlace::ThisComputer,
            Place::Folder(path) => TitlePlace::Folder(path),
        };
        fit_text(&row_title(&sources, place, words).title, TITLE_BYTES)
    }
}

/// What an account's conversations are called by.
#[derive(Debug, Default, PartialEq, Eq)]
struct Named {
    /// Those its list holds.
    rows: HashMap<String, Naming>,
    /// The person's own names, also of those the list does not hold yet.
    custom: HashMap<String, String>,
}

impl Named {
    fn of(parts: &TitleParts) -> Self {
        let custom: HashMap<String, String> = parts
            .labels
            .iter()
            .filter_map(|label| {
                let title = label.title.as_deref().filter(|title| !title.is_empty())?;
                Some((label.session.clone(), title.to_owned()))
            })
            .collect();
        let mut rows = HashMap::new();
        for indexed in &parts.conversations {
            rows.entry(indexed.session.clone()).or_insert_with(|| {
                let own = custom.get(&indexed.session).map(String::as_str);
                Naming::of(indexed, own, is_here(&parts.workspaces, &indexed.project))
            });
        }
        Self { rows, custom }
    }

    /// None leaves it to what the runner calls it, as its row in the list does.
    fn title(&self, session: &str, words: TitleWords<'_>) -> Option<String> {
        if let Some(naming) = self.rows.get(session) {
            return Some(naming.title(words));
        }
        self.custom
            .get(session)
            .map(|custom| fit_text(custom, TITLE_BYTES))
    }

    /// The sessions called otherwise than `before` called them.
    fn changed(&self, before: &Self) -> HashSet<String> {
        self.rows
            .keys()
            .chain(self.custom.keys())
            .chain(before.rows.keys())
            .chain(before.custom.keys())
            .filter(|session| {
                self.rows.get(*session) != before.rows.get(*session)
                    || self.custom.get(*session) != before.custom.get(*session)
            })
            .cloned()
            .collect()
    }
}

/// An account's titles as last read.
#[derive(Default)]
struct Book {
    named: Option<Arc<Named>>,
    /// When the read `named` came from began.
    read_from: Option<Instant>,
    /// When the last read began.
    began_at: Option<Instant>,
    /// What titles are made of may have changed since the last read began.
    is_dirty: bool,
    /// A read is under way, or waits for its turn.
    is_reading: bool,
    used_at: Option<Instant>,
}

impl Book {
    fn is_used(&self, now: Instant) -> bool {
        self.used_at
            .is_some_and(|at| now.saturating_duration_since(at) < FORGET_AFTER)
    }

    fn wants_reading(&self, now: Instant) -> bool {
        self.is_dirty
            || self
                .read_from
                .is_none_or(|at| now.saturating_duration_since(at) >= READ_AGAIN)
    }
}

/// Live conversations of an account whose titles changed.
#[derive(Debug, Clone)]
pub(crate) struct Renamed {
    pub(crate) account: InstanceId,
    pub(crate) sessions: Arc<HashSet<String>>,
}

/// The titles of every account's conversations a phone sees outside the list.
pub(crate) struct ChatTitles {
    lists: Arc<dyn Lists>,
    books: Mutex<HashMap<InstanceId, Book>>,
    renamed: broadcast::Sender<Renamed>,
}

impl ChatTitles {
    pub(crate) fn new(lists: Arc<dyn Lists>) -> Arc<Self> {
        Arc::new(Self {
            lists,
            books: Mutex::new(HashMap::new()),
            renamed: broadcast::channel(64).0,
        })
    }

    fn books(&self) -> MutexGuard<'_, HashMap<InstanceId, Book>> {
        self.books.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Accounts some of whose conversations are called otherwise from now on.
    pub(crate) fn renamed(&self) -> broadcast::Receiver<Renamed> {
        self.renamed.subscribe()
    }

    /// What `entry` is called in `language`, as its account's list has it; its own title while
    /// the list was not read yet or does not hold it. The list is read again soon when it may
    /// have changed.
    pub(crate) fn title(self: &Arc<Self>, entry: &ChatListEntry, language: Language) -> String {
        let account = entry.chat.instance;
        let (named, wants_reading) = {
            let now = Instant::now();
            let mut books = self.books();
            let book = books.entry(account).or_default();
            book.used_at = Some(now);
            (book.named.clone(), book.wants_reading(now))
        };
        if wants_reading {
            self.read_soon(account);
        }
        named
            .and_then(|named| named.title(&entry.chat.session, language.words()))
            .unwrap_or_else(|| entry.title.clone())
    }

    pub(crate) fn name(self: &Arc<Self>, entry: &mut ChatListEntry, language: Language) {
        entry.title = self.title(entry, language);
    }

    /// Names a page of `chat.list`, the titles of its accounts read now where they may have
    /// changed.
    pub(crate) async fn name_page(self: &Arc<Self>, page: &mut ChatListPage, language: Language) {
        let accounts: HashSet<InstanceId> = page
            .live
            .iter()
            .chain(&page.recent)
            .map(|entry| entry.chat.instance)
            .collect();
        self.ready(accounts).await;
        for entry in page.live.iter_mut().chain(page.recent.iter_mut()) {
            self.name(entry, language);
        }
    }

    /// Reads the titles of `accounts` now where they may have changed, waiting [`PAGE_WAIT`] at
    /// most; what is not read by then is read on.
    pub(crate) async fn ready(self: &Arc<Self>, accounts: impl IntoIterator<Item = InstanceId>) {
        let reads: Vec<InstanceId> = {
            let now = Instant::now();
            let mut books = self.books();
            accounts
                .into_iter()
                .filter(|account| {
                    let book = books.entry(*account).or_default();
                    book.used_at = Some(now);
                    book.wants_reading(now)
                })
                .collect()
        };
        let deadline = Instant::now() + PAGE_WAIT;
        let reads: Vec<_> = reads
            .into_iter()
            .map(|account| tokio::spawn(Arc::clone(self).read(account)))
            .collect();
        for read in reads {
            if tokio::time::timeout_at(deadline, read).await.is_err() {
                break;
            }
        }
    }

    /// Reads `account`'s titles once no read is under way, a while after the last began.
    fn read_soon(self: &Arc<Self>, account: InstanceId) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let mut wait = {
            let mut books = self.books();
            let book = books.entry(account).or_default();
            if book.is_reading {
                return;
            }
            book.is_reading = true;
            until_due(book, Instant::now())
        };
        let this = Arc::downgrade(self);
        runtime.spawn(async move {
            loop {
                tokio::time::sleep(wait).await;
                let Some(titles) = this.upgrade() else {
                    return;
                };
                Arc::clone(&titles).read(account).await;
                let now = Instant::now();
                let mut books = titles.books();
                let Some(book) = books.get_mut(&account) else {
                    return;
                };
                // What changed while it read is read next, while someone still asks.
                if !(book.is_dirty && book.is_used(now)) {
                    book.is_reading = false;
                    return;
                }
                wait = until_due(book, now);
            }
        });
    }

    async fn read(self: Arc<Self>, account: InstanceId) {
        let began = Instant::now();
        {
            let mut books = self.books();
            let book = books.entry(account).or_default();
            book.is_dirty = false;
            book.began_at = Some(began);
        }
        let named = match self.lists.titles(account).await {
            Ok(parts) => Arc::new(Named::of(&parts)),
            Err(error) => {
                tracing::debug!(code = %error.code, "an account's titles could not be read for the phones");
                return;
            }
        };
        let changed = {
            let mut books = self.books();
            let book = books.entry(account).or_default();
            if book.read_from.is_some_and(|at| at > began) {
                return;
            }
            book.read_from = Some(began);
            let before = book.named.replace(Arc::clone(&named));
            named.changed(before.as_deref().unwrap_or(&Named::default()))
        };
        if !changed.is_empty() {
            let _ = self.renamed.send(Renamed {
                account,
                sessions: Arc::new(changed),
            });
        }
    }

    /// Something titles of `account` are made of may have changed: read again soon while a phone
    /// hears of what changes.
    fn touch(self: &Arc<Self>, account: InstanceId) {
        let now = Instant::now();
        let is_followed = self.renamed.receiver_count() > 0;
        let should_read = {
            let mut books = self.books();
            books.retain(|_, book| book.is_used(now) || book.is_reading);
            match books.get_mut(&account) {
                Some(book) => {
                    book.is_dirty = true;
                    is_followed && book.is_used(now)
                }
                None => false,
            }
        };
        if should_read {
            self.read_soon(account);
        }
    }

    fn touch_all(self: &Arc<Self>) {
        let accounts: Vec<InstanceId> = self.books().keys().copied().collect();
        for account in accounts {
            self.touch(account);
        }
    }

    /// Follows what titles are made of until `shutdown`.
    pub(crate) fn start(self: &Arc<Self>, shutdown: CancellationToken) {
        let this = Arc::downgrade(self);
        let mut changes = self.lists.title_changes();
        tokio::spawn(async move {
            loop {
                let change = tokio::select! {
                    () = shutdown.cancelled() => return,
                    change = changes.recv() => change,
                };
                let Some(titles) = this.upgrade() else {
                    return;
                };
                match change {
                    Ok(account) => titles.touch(account),
                    Err(broadcast::error::RecvError::Lagged(_)) => titles.touch_all(),
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
    }
}

/// How long until the next read of `book` may begin.
fn until_due(book: &Book, now: Instant) -> Duration {
    book.began_at.map_or(Duration::ZERO, |at| {
        (at + limits::LIST_EVENT_INTERVAL).saturating_duration_since(now)
    })
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
