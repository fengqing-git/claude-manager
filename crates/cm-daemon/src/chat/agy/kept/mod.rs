//! What the daemon keeps of the conversations with an account's Antigravity, beside what `agy` has
//! itself: when each message was sent, its images and how its turn went ([`AgySaid`]), and the
//! whole past as viewers are shown it, which is read while no program runs that could be asked.
//! A folder for each conversation in the account's, for the person alone. It holds what was said
//! and done, never who is signed in, and goes with the conversation.

mod file;
#[cfg(test)]
mod tests;

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_chat::agy::AgySaid;
use cm_chat::agy::past::{AgyPast, AgyTurn};
use cm_conversations::is_uuid;
use cm_instance::without_agy_keys;

use self::file::{Line, Lines, STAGED};

/// Where they are in an account's folder.
const FOLDER: &str = "agy-conversations";
const SAID: &str = "said.jsonl";
const PAST: &str = "past.jsonl";
/// The message whose turn runs, with what the model said so far. It counts as long as nothing is
/// kept of how that turn went.
const SAYING: &str = "saying.jsonl";
const IMAGES: &str = "images";
/// No file takes longer to be made.
const HALF_MADE_FOR: Duration = Duration::from_secs(60);
/// No picture anybody can send is larger.
const MAX_IMAGE: u64 = 32 * 1024 * 1024;

/// What the model says comes in pieces, and whoever takes a key out of each does not see one that is
/// in two of them.
pub(crate) fn without_keys_in(mut past: AgyPast) -> AgyPast {
    for turn in &mut past.turns {
        turn.hide_in_answers(without_agy_keys);
    }
    past
}

/// The same of what was cut short.
fn without_keys(mut said: AgySaid) -> AgySaid {
    if let Some(cut) = &mut said.cut {
        cut.thought = without_agy_keys(&cut.thought);
        cut.text = without_agy_keys(&cut.text);
    }
    said
}

/// `None` for what no conversation is called.
fn folder_of(account: &Path, conversation: &str) -> Option<PathBuf> {
    let is_named = is_uuid(conversation);
    is_named.then(|| account.join(FOLDER).join(conversation.to_ascii_lowercase()))
}

/// What is known of a conversation before its program tells of it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    /// Oldest first.
    pub(crate) said: Vec<AgySaid>,
    /// The folder it worked in last, as Linux names it.
    pub(crate) cwd: Option<String>,
}

/// What was kept of `conversation` in the folder of its account. Blocking, as all else here.
pub(crate) fn known(account: &Path, conversation: &str) -> Known {
    let mut known = Known::default();
    let Some(folder) = folder_of(account, conversation) else {
        return known;
    };
    for line in read(&folder, SAID) {
        match line {
            Line::Said(said) => put(&mut known.said, *said),
            Line::Cwd(cwd) => known.cwd = Some(cwd),
            Line::Begin { .. } | Line::Turn(_) => {}
        }
    }
    for line in read(&folder, SAYING) {
        if let Line::Said(said) = line {
            let mut of_it = known.said.iter().filter(|one| one.id == said.id);
            if !of_it.any(|one| one.turn.is_some()) {
                put(&mut known.said, *said);
            }
        }
    }
    known
}

/// The past of `conversation` as it was kept; `None` where there is none.
pub(crate) fn past(account: &Path, conversation: &str) -> Option<AgyPast> {
    let past = past_in(&folder_of(account, conversation)?);
    (!past.turns.is_empty()).then_some(past)
}

/// A picture of the person's, as it was sent.
pub(crate) fn image(account: &Path, conversation: &str, image: &str) -> Option<Vec<u8>> {
    let folder = folder_of(account, conversation)?;
    let file = cm_platform::open_without_links(&image_in(&folder, image)?).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_IMAGE).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

/// The conversation was deleted.
pub(crate) fn remove(account: &Path, conversation: &str) -> io::Result<()> {
    folder_of(account, conversation).map_or(Ok(()), |folder| gone(&folder))
}

/// Every conversation was, with the account's records.
#[allow(dead_code, reason = "no conversation is deleted yet")]
pub(crate) fn remove_all(account: &Path) -> io::Result<()> {
    gone(&account.join(FOLDER))
}

fn gone(folder: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(folder) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

fn read(folder: &Path, name: &str) -> Vec<Line> {
    file::read(&folder.join(name)).unwrap_or_else(|error| {
        tracing::warn!(kind = ?error.kind(), "what was kept of a conversation could not be read");
        Vec::new()
    })
}

fn past_in(folder: &Path) -> AgyPast {
    let mut past = AgyPast::default();
    for line in read(folder, PAST) {
        if let Line::Turn(turn) = line {
            past.take(turn);
        }
    }
    past
}

/// An image's name is the daemon's own.
fn image_in(folder: &Path, image: &str) -> Option<PathBuf> {
    let is_plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    let is_name = (1..=80).contains(&image.len()) && image.bytes().all(is_plain);
    is_name.then(|| folder.join(IMAGES).join(image))
}

/// In the place of what was kept before of the same message, else behind the others.
fn put(known: &mut Vec<AgySaid>, said: AgySaid) {
    match known.iter_mut().rev().find(|one| one.id == said.id) {
        Some(one) => *one = said,
        None => known.push(said),
    }
}

/// What the runner of one conversation writes. Each write is on the disk once it returns; one that
/// fails is made up for by the next that does not.
#[derive(Clone)]
pub(crate) struct Keeper(Arc<Mutex<Files>>);

struct Files {
    /// The account's.
    account: PathBuf,
    /// The conversation's; none before it has a name.
    folder: Option<PathBuf>,
    /// The one's this is a fork of, which has the pictures of what was said before.
    origin: Option<PathBuf>,
    known: Known,
    said: Lines,
    past: Lines,
    /// What earlier writers left half-made is gone.
    is_cleared: bool,
}

impl Keeper {
    /// `known` is what is kept of `conversation`, or, without that, of the one it is made from.
    pub(crate) fn new(account: PathBuf, conversation: Option<&str>, known: Known) -> Self {
        let folder = conversation.and_then(|name| folder_of(&account, name));
        let is_there = folder.is_some();
        Self(Arc::new(Mutex::new(Files {
            account,
            folder,
            origin: None,
            known: if is_there { known } else { Known::default() },
            said: Lines::default(),
            past: Lines::default(),
            is_cleared: false,
        })))
    }

    /// It is a fork of `session`.
    pub(crate) fn made_from(self, session: &str) -> Self {
        let mut files = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        files.origin = folder_of(&files.account, session);
        drop(files);
        self
    }

    async fn write(&self, write: impl FnOnce(&mut Files) -> io::Result<()> + Send + 'static) {
        let files = Arc::clone(&self.0);
        let written = tokio::task::spawn_blocking(move || {
            let mut files = files.lock().unwrap_or_else(PoisonError::into_inner);
            // Nothing brings back the folder of an account that was deleted.
            std::fs::metadata(&files.account)?;
            write(&mut files)
        });
        let kind = match written.await {
            Ok(Ok(())) => return,
            Ok(Err(error)) => error.kind(),
            Err(_) => io::ErrorKind::Other,
        };
        tracing::warn!(
            ?kind,
            "what a conversation with Antigravity said could not be kept"
        );
    }

    /// The conversation is this one from now on: what was kept of it under another name goes on
    /// under this one.
    pub(crate) async fn name(&self, conversation: &str, cwd: &str) {
        let (conversation, cwd) = (conversation.to_owned(), cwd.to_owned());
        self.write(move |files| files.name(&conversation, cwd))
            .await;
    }

    pub(crate) async fn say(&self, said: Vec<AgySaid>) {
        let said = said.into_iter().map(without_keys).collect();
        self.write(move |files| files.say(said)).await;
    }

    /// `said` with what the model said so far, in the place of what was written of that before.
    pub(super) async fn saying(&self, said: AgySaid) {
        let said = without_keys(said);
        self.write(move |files| files.saying(said)).await;
    }

    /// Its whole past, as the program just told it.
    pub(crate) async fn begin(&self, past: AgyPast) {
        let past = without_keys_in(past);
        self.write(move |files| files.write_past(past.turns)).await;
    }

    pub(super) async fn add(&self, turns: Vec<AgyTurn>) {
        let past = without_keys_in(AgyPast { turns });
        self.write(move |files| files.add(past.turns)).await;
    }

    pub(super) async fn picture(&self, image: String, bytes: Vec<u8>) {
        self.write(move |files| files.picture(&image, &bytes)).await;
    }
}

impl Files {
    fn name(&mut self, conversation: &str, cwd: String) -> io::Result<()> {
        let Some(folder) = folder_of(&self.account, conversation) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let is_moved = self.known.cwd.as_ref() != Some(&cwd);
        self.known.cwd = Some(cwd.clone());
        let before = self.folder.replace(folder.clone());
        if let Some(before) = before.filter(|before| *before != folder) {
            (self.said, self.past) = (Lines::default(), Lines::default());
            match std::fs::rename(&before, &folder) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                _ => {}
            }
        }
        if is_moved {
            self.append_said(vec![Line::Cwd(cwd)])?;
        }
        Ok(())
    }

    fn say(&mut self, said: Vec<AgySaid>) -> io::Result<()> {
        self.clear();
        for one in &said {
            put(&mut self.known.said, one.clone());
        }
        let pictures = self.take_over_pictures(&said);
        let is_over = said.iter().any(|said| said.turn.is_some());
        self.append_said(said.into_iter().map(Line::from).collect())?;
        if let Some(folder) = self.folder.as_ref().filter(|_| is_over) {
            // One that stays is of no account any more.
            let _ = std::fs::remove_file(folder.join(SAYING));
        }
        pictures
    }

    /// A writer that is killed leaves what it was writing: words that nothing else would take away.
    fn clear(&mut self) {
        let Some(folder) = self.folder.as_ref().filter(|_| !self.is_cleared) else {
            return;
        };
        self.is_cleared = true;
        let folders = [folder.clone(), folder.join(IMAGES)].into_iter();
        for file in folders
            .filter_map(|folder| std::fs::read_dir(folder).ok())
            .flatten()
            .flatten()
        {
            let is_staged = file.file_name().to_string_lossy().starts_with(STAGED);
            let written = file.metadata().and_then(|file| file.modified());
            let age = written.ok().and_then(|at| at.elapsed().ok());
            if is_staged && age.is_some_and(|age| age > HALF_MADE_FOR) {
                let _ = std::fs::remove_file(file.path());
            }
        }
    }

    fn saying(&self, said: AgySaid) -> io::Result<()> {
        match &self.folder {
            Some(folder) => file::replace_soon(&folder.join(SAYING), &[Line::from(said)]),
            None => Ok(()),
        }
    }

    /// A fork has the pictures of what it begins with for itself: the other may be deleted.
    fn take_over_pictures(&self, said: &[AgySaid]) -> io::Result<()> {
        let Some((folder, origin)) = self.folder.as_ref().zip(self.origin.as_ref()) else {
            return Ok(());
        };
        for image in said.iter().flat_map(|one| &one.images) {
            let paths = image_in(folder, &image.id).zip(image_in(origin, &image.id));
            let Some((own, others)) = paths.filter(|(own, _)| !own.exists()) else {
                continue;
            };
            let mut others = match cm_platform::open_without_links(&others) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                others => others?.take(MAX_IMAGE),
            };
            file::replace(&own, |out| io::copy(&mut others, out).map(|_| ()))?;
        }
        Ok(())
    }

    /// Makes the file anew where it holds far more than counts, or where a write failed.
    fn append_said(&mut self, lines: Vec<Line>) -> io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let known = &self.known;
        let whole = || {
            let cwd = known.cwd.clone().map(Line::Cwd);
            cwd.into_iter()
                .chain(known.said.iter().cloned().map(Line::from))
                .collect()
        };
        self.said.append(&folder.join(SAID), &lines, whole)
    }

    fn add(&mut self, turns: Vec<AgyTurn>) -> io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let lines: Vec<Line> = turns.into_iter().map(Line::Turn).collect();
        let whole = || {
            let mut past = past_in(folder);
            for line in &lines {
                if let Line::Turn(turn) = line {
                    past.take(turn.clone());
                }
            }
            past.turns.into_iter().map(Line::Turn).collect()
        };
        self.past.append(&folder.join(PAST), &lines, whole)
    }

    fn write_past(&mut self, turns: Vec<AgyTurn>) -> io::Result<()> {
        let Some(folder) = &self.folder else {
            return Ok(());
        };
        let lines: Vec<Line> = turns.into_iter().map(Line::Turn).collect();
        self.past.replace(&folder.join(PAST), &lines)
    }

    fn picture(&self, image: &str, bytes: &[u8]) -> io::Result<()> {
        let folder = self.folder.as_deref();
        let Some(path) = folder.and_then(|folder| image_in(folder, image)) else {
            return Ok(());
        };
        if path.exists() {
            return Ok(());
        }
        file::replace(&path, |out| out.write_all(bytes))
    }
}
