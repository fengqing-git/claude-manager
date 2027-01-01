//! Whether Claude Code takes a conversation up without asking whose it is ("This session belongs
//! to another account"): in a conversation the daemon starts by itself nobody answers that, and
//! it waits there.
//!
//! Claude Code writes in the record whom it runs as: the claude.ai account and organization
//! (`{"type":"session-owner","accountUuid":…,"organizationUuid":…}`), or, working with an API,
//! through a gateway too, where it has the key from alone, whichever key it is:
//! `"accountUuid":"ANTHROPIC_API_KEY"`, `ANTHROPIC_AUTH_TOKEN` or `apiKeyHelper`. It asks when
//! another account takes the conversation up. When a key takes up an account's, an account a
//! key's, or a key from elsewhere than the record's, a switch of Anthropic's decides whether it
//! asks: 2.1.358 with the switches it is given goes on, and asks once that one is on. From one
//! key to another of the same place it does not ask. With a long-lived token or a cloud it writes
//! no such line and asks nobody. A record without that line (an older Claude Code's) is nobody's.
//! With conversation sync every account reads the one library (`docs/conversation-sync.md`), so
//! an account comes to records others wrote. [`judge`] decides:
//!
//! - The same sign-in, a key from where the record's was, or nobody's record: the same session
//!   goes on.
//! - Another sign-in of the same organization, whose conversations the person agreed may go on
//!   so ([`Consent`]): the same session goes on, and what Claude Code asks is answered for them.
//! - A key on either side, under the account that ran it last: the same session goes on. Should
//!   Claude Code ask after all, whoever started it leaves it for a new conversation, from a brief
//!   (`RunnerStatus::asks_whose`); nothing went in by then.
//! - Otherwise a new conversation, from a brief. So too when the record or whom Claude Code runs
//!   as cannot be read, except under that account, which goes on as ever then.
//!
//! Other lines that say whose the history is count as well: one that withholds it from other
//! sign-ins (`history-suppression`), and one that names another organization. The record is never
//! written to: whose a conversation is stays Claude Code's to say.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::Duration;

use cm_instance::EnginePlace;
use cm_model::{ClaudeEngineSetting, InstanceId};
use cm_proto::chat::is_session_id;
use cm_proto::{ClaudeEngine, InstanceState};
use futures::future::join_all;
use memchr::memmem;
use serde::Deserialize;
use serde_json::{Map, Value};
use uuid::Uuid;

use super::owners::has_record;
use super::record_lookup;
use crate::daemon::Daemon;
use crate::instance::InstanceHandle;
use crate::runtime::Account;

const PROBE: &str = include_str!("session_owner.py");
const PROBE_TIME: Duration = Duration::from_secs(20);
const MAX_PROBE_OUTPUT: usize = 1024;
/// How long each account may take to say whom it runs as while a phone waits.
const SAYS_WITHIN: Duration = Duration::from_secs(5);
/// How long a Linux that does not run is waited for, to read whom it runs as.
const START_TIME: Duration = Duration::from_mins(5);
const CHUNK: u64 = 4 * 1024 * 1024;
/// A line this long that holds a mark cannot be read.
const MAX_LINE: u64 = 4 * 1024 * 1024;
/// What a line that says whose the history is holds, with its quotes: escaped inside a
/// message's text, so never found there.
const MARKS: [&[u8]; 5] = [
    br#""session-owner""#,
    br#""history-suppression""#,
    br#""credential_org""#,
    br#""preCompactOrganizations""#,
    br#""hybrid-organization""#,
];
/// Keys whose values name organizations parts of the history came from.
const ORGANIZATION_KEYS: [&str; 2] = ["credential_org", "preCompactOrganizations"];
/// A Claude sign-in as Claude Code tells conversations apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Login {
    pub(crate) account: Uuid,
    pub(crate) organization: Uuid,
}

/// Whom a `claude` runs as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunsAs {
    SignIn(Login),
    /// A key from there, whichever: Claude Code does not tell one from another.
    Key(KeyFrom),
}

impl RunsAs {
    fn name(self) -> &'static str {
        match self {
            Self::SignIn(_) => "sign-in",
            Self::Key(from) => from.name(),
        }
    }
}

/// Where Claude Code has the key from that it works with, as its owner lines name it in place of
/// an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub(crate) enum KeyFrom {
    #[serde(rename = "ANTHROPIC_API_KEY")]
    ApiKey,
    /// A gateway's token.
    #[serde(rename = "ANTHROPIC_AUTH_TOKEN")]
    AuthToken,
    /// A program of the person's.
    #[serde(rename = "apiKeyHelper")]
    Helper,
}

impl KeyFrom {
    const ALL: [Self; 3] = [Self::ApiKey, Self::AuthToken, Self::Helper];

    fn name(self) -> &'static str {
        match self {
            Self::ApiKey => "ANTHROPIC_API_KEY",
            Self::AuthToken => "ANTHROPIC_AUTH_TOKEN",
            Self::Helper => "apiKeyHelper",
        }
    }

    fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|from| from.name() == name)
    }
}

impl From<Login> for RunsAs {
    fn from(login: Login) -> Self {
        Self::SignIn(login)
    }
}

/// What a record says of whose it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Owners {
    /// The sign-ins its owner lines name, each once, in the order first named.
    pub(crate) logins: Vec<Login>,
    /// Where the keys its owner lines name are from, each once.
    pub(crate) keys: Vec<KeyFrom>,
    /// The organizations other lines say parts of its history came from.
    pub(crate) organizations: Vec<Uuid>,
    /// A line withholds its history from other sign-ins.
    pub(crate) is_withheld: bool,
    /// One of those lines could not be read: its format changed, or it is cut short.
    pub(crate) is_unreadable: bool,
}

impl Owners {
    /// Nothing in it says whose it is: Claude Code asks nobody.
    pub(crate) fn is_nobodys(&self) -> bool {
        !self.names_somebody()
            && self.organizations.is_empty()
            && !self.is_withheld
            && !self.is_unreadable
    }

    fn names_somebody(&self) -> bool {
        !self.keys.is_empty() || !self.logins.is_empty()
    }

    /// Whoever takes it up takes up another one's too: its owner lines name both a key and a
    /// sign-in, or keys from several places, as those of an account that went over to an API do.
    fn is_of_several_kinds(&self) -> bool {
        self.keys.len() > 1 || (!self.keys.is_empty() && !self.logins.is_empty())
    }

    fn unreadable() -> Self {
        Self {
            is_unreadable: true,
            ..Self::default()
        }
    }

    fn add(&mut self, other: Self) {
        for login in other.logins {
            self.add_login(login);
        }
        for organization in other.organizations {
            self.add_organization(organization);
        }
        for from in other.keys {
            self.add_key(from);
        }
        self.is_withheld |= other.is_withheld;
        self.is_unreadable |= other.is_unreadable;
    }

    fn add_login(&mut self, login: Login) {
        if !self.logins.contains(&login) {
            self.logins.push(login);
        }
    }

    fn add_key(&mut self, from: KeyFrom) {
        if !self.keys.contains(&from) {
            self.keys.push(from);
        }
    }

    fn add_organization(&mut self, organization: Uuid) {
        if !self.organizations.contains(&organization) {
            self.organizations.push(organization);
        }
    }

    /// What one line that holds a mark says.
    fn read_line(&mut self, line: &[u8]) {
        let Ok(Value::Object(record)) = serde_json::from_slice::<Value>(line) else {
            self.is_unreadable = true;
            return;
        };
        let kind = record.get("type").and_then(Value::as_str);
        match kind {
            Some("session-owner") => match owner_of(&record) {
                Some(RunsAs::SignIn(login)) => self.add_login(login),
                Some(RunsAs::Key(from)) => self.add_key(from),
                None => self.is_unreadable = true,
            },
            Some("history-suppression") => self.is_withheld = true,
            Some("hybrid-organization") => {
                for (key, value) in &record {
                    if key.to_ascii_lowercase().contains("org") {
                        ids_in(value, &mut |id| self.add_organization(id));
                    }
                }
            }
            _ => {}
        }
        organizations_under(&record, &mut |id| self.add_organization(id));
    }
}

/// Whom an owner line names; `None` when it cannot be read. So too for a key's line that names an
/// organization: a Claude Code that writes one may tell keys apart by it.
fn owner_of(record: &Map<String, Value>) -> Option<RunsAs> {
    let account = record.get("accountUuid")?.as_str()?;
    let organization = record.get("organizationUuid").filter(|id| !id.is_null());
    if let Some(from) = KeyFrom::named(account) {
        return organization.is_none().then_some(RunsAs::Key(from));
    }
    Some(RunsAs::SignIn(Login {
        account: Uuid::parse_str(account).ok()?,
        organization: Uuid::parse_str(organization?.as_str()?).ok()?,
    }))
}

/// The ids under [`ORGANIZATION_KEYS`] anywhere in `record`.
fn organizations_under(record: &Map<String, Value>, found: &mut impl FnMut(Uuid)) {
    for (key, value) in record {
        if ORGANIZATION_KEYS.contains(&key.as_str()) {
            ids_in(value, found);
            continue;
        }
        match value {
            Value::Object(inner) => organizations_under(inner, found),
            Value::Array(items) => {
                for item in items {
                    if let Value::Object(inner) = item {
                        organizations_under(inner, found);
                    }
                }
            }
            _ => {}
        }
    }
}

fn ids_in(value: &Value, found: &mut impl FnMut(Uuid)) {
    match value {
        Value::String(text) => {
            if let Ok(id) = Uuid::parse_str(text) {
                found(id);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| ids_in(item, found)),
        Value::Object(fields) => fields.values().for_each(|item| ids_in(item, found)),
        _ => {}
    }
}

/// What `file` says of whose it is, read through to its end. Blocking.
pub(crate) fn read_owners(file: &mut File) -> io::Result<Owners> {
    let len = file.metadata()?.len();
    let finders: Vec<memmem::Finder<'static>> = MARKS
        .iter()
        .map(|mark| memmem::Finder::new(*mark))
        .collect();
    let overlap = MARKS.iter().map(|mark| mark.len()).max().unwrap_or(1) as u64 - 1;
    let mut owners = Owners::default();
    // Where the last line read ends: its other marks were read with it.
    let mut read_to = 0;
    let mut start = 0;
    while start < len {
        let end = (start + CHUNK).min(len);
        let chunk = read_at(file, start, (end + overlap).min(len) - start)?;
        let mut hits: Vec<usize> = finders
            .iter()
            .flat_map(|finder| finder.find_iter(&chunk))
            .filter(|at| start + (*at as u64) < end)
            .collect();
        hits.sort_unstable();
        for at in hits {
            if start + at as u64 >= read_to {
                read_to = read_line_at(file, &chunk, start, at, len, &mut owners)?;
            }
        }
        start = end;
    }
    Ok(owners)
}

/// Reads the line the mark at `at` in `chunk`, which begins at `start` of the file, is in; gives
/// where it ends.
fn read_line_at(
    file: &mut File,
    chunk: &[u8],
    start: u64,
    at: usize,
    len: u64,
    owners: &mut Owners,
) -> io::Result<u64> {
    let chunk_end = start + chunk.len() as u64;
    let found = start + at as u64;
    let line_start = match memchr::memrchr(b'\n', &chunk[..at]) {
        Some(newline) => Some(start + newline as u64 + 1),
        None if start == 0 => Some(0),
        None => {
            let low = found.saturating_sub(MAX_LINE).min(start);
            let before = read_at(file, low, start - low)?;
            match memchr::memrchr(b'\n', &before) {
                Some(newline) => Some(low + newline as u64 + 1),
                None if low == 0 => Some(0),
                None => None,
            }
        }
    };
    let line_end = match memchr::memchr(b'\n', &chunk[at..]) {
        Some(newline) => Some(found + newline as u64),
        None if chunk_end == len => Some(len),
        None => {
            let high = found.saturating_add(MAX_LINE).min(len).max(chunk_end);
            let after = read_at(file, chunk_end, high - chunk_end)?;
            match memchr::memchr(b'\n', &after) {
                Some(newline) => Some(chunk_end + newline as u64),
                None if high == len => Some(len),
                None => None,
            }
        }
    };
    let (Some(line_start), Some(line_end)) = (line_start, line_end) else {
        owners.is_unreadable = true;
        return Ok(found + 1);
    };
    if line_end - line_start > MAX_LINE {
        owners.is_unreadable = true;
    } else if line_start >= start && line_end <= chunk_end {
        let from = (line_start - start) as usize;
        owners.read_line(&chunk[from..from + (line_end - line_start) as usize]);
    } else {
        owners.read_line(&read_at(file, line_start, line_end - line_start)?);
    }
    Ok(line_end)
}

fn read_at(file: &mut File, start: u64, length: u64) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; usize::try_from(length).map_err(io::Error::other)?];
    file.seek(SeekFrom::Start(start))?;
    file.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// What `account`'s records on this computer say of whose `session` is, every copy of it
/// together; `None` when none of them holds it, as when they are only in its Linux.
pub(crate) async fn owners_here(
    daemon: &Daemon,
    account: InstanceId,
    session: &str,
) -> Option<Owners> {
    if !is_session_id(session) {
        return None;
    }
    let (list, _, is_here) = record_lookup::here(daemon, account).await.ok()?;
    if !is_here {
        return None;
    }
    let session = session.to_owned();
    tokio::task::spawn_blocking(move || {
        let name = format!("{session}.jsonl");
        let paths: Vec<PathBuf> = list
            .folders
            .iter()
            .filter(|folder| has_record(folder, &session))
            .map(|folder| folder.join(&name))
            .collect();
        if paths.is_empty() {
            return None;
        }
        let mut owners = Owners::default();
        for path in paths {
            let read =
                cm_platform::open_without_links(&path).and_then(|mut file| read_owners(&mut file));
            owners.add(read.unwrap_or_else(|_| Owners::unreadable()));
        }
        Some(owners)
    })
    .await
    .ok()
    .flatten()
}

/// Who takes a conversation up: an account, and what decides the engine its `claude` starts
/// with: its own choice, else what it last ran with, else the account's setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Taker {
    pub(crate) account: InstanceId,
    pub(crate) choice: Option<ClaudeEngine>,
    pub(crate) last: Option<ClaudeEngine>,
}

/// The sign-in `taker`'s `claude` would run as, as [`runs_as`] tells it; `None` for a key too.
pub(crate) async fn login(daemon: &Daemon, taker: Taker, may_start: bool) -> Option<Login> {
    match runs_as(daemon, taker, may_start).await? {
        RunsAs::SignIn(login) => Some(login),
        RunsAs::Key(_) => None,
    }
}

/// Whom `taker`'s `claude` would run as; `None` when that cannot be told. With `may_start` its
/// Linux is started for it, and waited for a while; else one that does not run says nothing.
async fn runs_as(daemon: &Daemon, taker: Taker, may_start: bool) -> Option<RunsAs> {
    if may_start {
        let prepared = crate::team::linux::prepare(daemon, taker.account);
        tokio::time::timeout(START_TIME, prepared)
            .await
            .ok()?
            .ok()?;
    }
    let handle = daemon.instances.get(taker.account)?;
    if !is_running(&handle) {
        return None;
    }
    let linux = handle.account()?.clone();
    let place = place(&handle, &linux, taker).await?;
    ask(&linux, place).await
}

fn is_running(handle: &InstanceHandle) -> bool {
    handle.with_status(|status| status.state == InstanceState::Running)
}

/// Where `taker`'s `claude` keeps the sign-in it would start with, as the engine is decided when
/// it starts (`engines::launch`).
async fn place(handle: &InstanceHandle, linux: &Account, taker: Taker) -> Option<EnginePlace> {
    let setting = handle.engine_setting();
    let is_own = matches!(
        (taker.choice, taker.last, setting),
        (Some(ClaudeEngine::Cli), ..) | (None, None, ClaudeEngineSetting::Cli)
    );
    if is_own {
        return Some(EnginePlace::Own);
    }
    let engines = linux.read_engines().await.ok()?;
    let kept = taker.last.map(|last| engines.goes_on_with(last));
    Some(match engines.resolve(taker.choice.or(kept), setting) {
        ClaudeEngine::Desktop if !engines.is_one_sign_in => EnginePlace::Second,
        ClaudeEngine::Cli | ClaudeEngine::Desktop => EnginePlace::Own,
    })
}

/// Whom Claude Code runs as in `place`, as its Linux says.
async fn ask(linux: &Account, place: EnginePlace) -> Option<RunsAs> {
    let output = linux
        .service_output(probe_argv(place), MAX_PROBE_OUTPUT, PROBE_TIME)
        .await
        .inspect_err(
            |error| tracing::debug!(%error, "could not ask Linux whom Claude Code runs as"),
        )
        .ok()?;
    parse_answer(&output)
}

fn probe_argv(place: EnginePlace) -> Vec<String> {
    let place = match place {
        EnginePlace::Own => "own",
        EnginePlace::Second => "second",
    };
    ["python3", "-I", "-c", PROBE, place]
        .into_iter()
        .map(str::to_owned)
        .collect()
}

fn parse_answer(output: &[u8]) -> Option<RunsAs> {
    #[derive(Deserialize)]
    struct Answer {
        key: Option<KeyFrom>,
        account: Option<String>,
        organization: Option<String>,
    }
    let answer: Answer = serde_json::from_slice(output).ok()?;
    if let Some(from) = answer.key {
        return Some(RunsAs::Key(from));
    }
    Some(RunsAs::SignIn(Login {
        account: Uuid::parse_str(&answer.account?).ok()?,
        organization: Uuid::parse_str(&answer.organization?).ok()?,
    }))
}

/// The person's agreement that conversations go on under another sign-in of the same
/// organization, which answers Claude Code's question for them; set once on the daemon
/// (`Daemon::session_consent`).
pub(crate) trait Consent: Send + Sync {
    /// Whether the person agreed that one sign-in of `organization` goes on with conversations
    /// of another one of it.
    fn has_agreed(&self, organization: Uuid) -> bool;
}

/// Nobody agreed to anything.
pub(crate) struct NoConsent;

impl Consent for NoConsent {
    fn has_agreed(&self, _: Uuid) -> bool {
        false
    }
}

fn consent(daemon: &Daemon) -> &dyn Consent {
    match daemon.session_consent.get() {
        Some(consent) => consent.as_ref(),
        None => &NoConsent,
    }
}

/// How whoever takes a conversation up comes to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Crossing {
    /// The same session goes on (`--resume`).
    Resume,
    /// The same session goes on as `to`, another sign-in of the organization of `from`, whose
    /// record it is: Claude Code asks, and the person's agreement answers.
    Agreed { from: Login, to: Login },
    /// A new conversation, from a brief.
    Anew,
}

impl Crossing {
    pub(crate) fn is_anew(self) -> bool {
        self == Self::Anew
    }

    fn name(self) -> &'static str {
        match self {
            Self::Resume => "resume",
            Self::Agreed { .. } => "agreed",
            Self::Anew => "anew",
        }
    }
}

/// What the record says against whom it is taken up as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Nobodys,
    Same,
    /// One other sign-in's.
    Other {
        from: Login,
        to: Login,
    },
    /// A key's for a sign-in, a sign-in's for a key, or a key's from elsewhere: Claude Code may
    /// ask, or not.
    Keyed,
    /// Several others', another organization's, or withheld from others.
    Foreign,
    Unknown,
}

fn compare(owners: &Owners, runs_as: Option<RunsAs>) -> Verdict {
    if owners.is_withheld {
        return Verdict::Foreign;
    }
    if owners.is_nobodys() {
        return Verdict::Nobodys;
    }
    match runs_as {
        None => Verdict::Unknown,
        Some(RunsAs::Key(from)) => compare_with_key(owners, from),
        Some(RunsAs::SignIn(login)) => compare_with_login(owners, login),
    }
}

fn compare_with_key(owners: &Owners, from: KeyFrom) -> Verdict {
    if !owners.logins.is_empty() || owners.keys.iter().any(|key| *key != from) {
        Verdict::Keyed
    } else if owners.is_unreadable || !owners.organizations.is_empty() {
        // Which organization a key is of cannot be told.
        Verdict::Unknown
    } else {
        Verdict::Same
    }
}

fn compare_with_login(owners: &Owners, login: Login) -> Verdict {
    let is_of_another = owners
        .organizations
        .iter()
        .any(|organization| *organization != login.organization);
    if is_of_another {
        return Verdict::Foreign;
    }
    let others: Vec<Login> = owners
        .logins
        .iter()
        .copied()
        .filter(|owner| *owner != login)
        .collect();
    match others.as_slice() {
        [] if !owners.keys.is_empty() => Verdict::Keyed,
        _ if !owners.keys.is_empty() => Verdict::Foreign,
        [] if owners.is_unreadable => Verdict::Unknown,
        [] => Verdict::Same,
        [from] if !owners.is_unreadable => Verdict::Other {
            from: *from,
            to: login,
        },
        _ => Verdict::Foreign,
    }
}

/// How a `claude` that runs as `runs_as` comes to a conversation whose record says `owners`: the
/// one rule. `runs_as` is `None` when it cannot be read; `is_own`: the account that ran it last
/// takes it up again, and goes on as ever with what cannot be read, and with what it wrote before
/// it went over to an API, or from one.
pub(crate) fn judge(
    owners: &Owners,
    runs_as: Option<impl Into<RunsAs>>,
    is_own: bool,
    consent: &dyn Consent,
) -> Crossing {
    match compare(owners, runs_as.map(Into::into)) {
        Verdict::Nobodys | Verdict::Same => Crossing::Resume,
        Verdict::Keyed | Verdict::Unknown if is_own => Crossing::Resume,
        Verdict::Other { from, to }
            if from.organization == to.organization && consent.has_agreed(to.organization) =>
        {
            Crossing::Agreed { from, to }
        }
        Verdict::Other { .. } | Verdict::Foreign | Verdict::Keyed | Verdict::Unknown => {
            Crossing::Anew
        }
    }
}

/// How `taker` comes to `session`, which the account `from` ran last when that is known: from
/// what `taker`'s records here say and whom it runs as, for which its Linux is started. A record
/// only in its Linux goes on as ever under its own account, else anew.
pub(crate) async fn crossing(
    daemon: &Daemon,
    session: &str,
    taker: Taker,
    from: Option<InstanceId>,
) -> Crossing {
    let is_own = from == Some(taker.account);
    let Some(owners) = owners_here(daemon, taker.account, session).await else {
        return if is_own {
            Crossing::Resume
        } else {
            Crossing::Anew
        };
    };
    if owners.is_nobodys() {
        return Crossing::Resume;
    }
    let is_never_its = owners.is_withheld || (!is_own && owners.is_of_several_kinds());
    let taken_up_as = if is_never_its {
        None
    } else {
        runs_as(daemon, taker, true).await
    };
    let crossing = judge(&owners, taken_up_as, is_own, consent(daemon));
    tracing::info!(
        instance = %taker.account,
        own = is_own,
        runs_as = taken_up_as.map_or("unknown", RunsAs::name),
        crossing = crossing.name(),
        "the record of a conversation to take up names whose it is"
    );
    crossing
}

/// Those of `takers` that run as whom `session`'s record names, so that Claude Code takes it up
/// there without asking whose it is; none when it names nobody. Only accounts whose Linux runs
/// are asked.
pub(crate) async fn signed_in_as_owner(
    daemon: &Daemon,
    session: &str,
    takers: &[Taker],
) -> Vec<InstanceId> {
    let is_up = |taker: &Taker| {
        let handle = daemon.instances.get(taker.account);
        handle.is_some_and(|handle| is_running(&handle))
    };
    let takers: Vec<Taker> = takers.iter().copied().filter(is_up).collect();
    let mut read = None;
    for taker in &takers {
        read = owners_here(daemon, taker.account, session).await;
        if read.is_some() {
            break;
        }
    }
    let owners = match read {
        Some(read) if read.names_somebody() && !read.is_withheld && !read.is_of_several_kinds() => {
            read
        }
        _ => return Vec::new(),
    };
    let asked: Vec<_> = takers
        .into_iter()
        .map(|taker| (taker.account, runs_as(daemon, taker, false)))
        .collect();
    those_of_its_owner(&owners, asked).await
}

/// Those of `asked` that say they run as whom `owners` names, in the order given. All are asked
/// at once: one whose Linux hangs holds up the others no longer than [`SAYS_WITHIN`], and counts
/// as one that cannot tell.
async fn those_of_its_owner(
    owners: &Owners,
    asked: Vec<(InstanceId, impl Future<Output = Option<RunsAs>>)>,
) -> Vec<InstanceId> {
    let answers = asked.into_iter().map(|(account, says)| async move {
        let runs_as = tokio::time::timeout(SAYS_WITHIN, says).await.ok().flatten();
        (compare(owners, runs_as) == Verdict::Same).then_some(account)
    });
    join_all(answers).await.into_iter().flatten().collect()
}

#[cfg(test)]
#[path = "session_owner_tests.rs"]
mod tests;
