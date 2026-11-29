//! A task's handoff pack (交接包, `docs/role-teams.md`〈交接包（B）〉): its checklist, the
//! decisions made and why, open questions, what changed on its branch, the start of its last
//! report and the conversation a member can take up. Members write it with `checkpoint`;
//! Claude Manager refreshes it from the board after each run and, for members that do not
//! check in, from their to-do lists. A member taking the task over reads it as
//! [`super::render::render`] words it.
//!
//! Part A keeps packs in the store (`team_handoffs`). Until its functions are merged in they
//! are kept in memory; every read and write goes through [`Team::stored_handoff`] and
//! [`Team::keep_handoff`], so switching over is those two.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_proto::{
    Event, HostAgentKind, MAX_DECISIONS, MAX_HANDOFF_ITEM_CHARS, MAX_PACK_REPORT_BYTES,
    MAX_PROGRESS_ITEMS, TeamDecision, TeamHandoff, TeamHandoffSource, TeamJobItem, TeamMemberName,
    TeamMemberRef, TeamProgressCount, TeamProgressItem, TeamProgressState, TeamTodoStatus,
    TeamWorkerKind,
};
use jiff::Timestamp;

use super::super::Team;
use super::super::board::{Entry, Worker};
use super::checkpoint::{Checkpoint, Cleaned};
use super::place::team_of;
use super::secrets;

/// Largest pack kept, as JSON: what part A's `team_handoffs.body` takes.
pub(in crate::team) const MAX_PACK_BYTES: usize = 64 * 1024;

/// The packs, and who finished which checklist item when.
#[derive(Default)]
pub(in crate::team) struct Packs {
    /// By task: the member that first marked each item done, and when. For the steps of each
    /// executor (`handoff_view`); not part of the pack.
    done_by: Mutex<HashMap<String, DoneMarks>>,
    /// One change to a pack at a time.
    writing: tokio::sync::Mutex<()>,
}

/// By checklist item: who first marked it done, and when.
pub(in crate::team) type DoneMarks = HashMap<String, (TeamMemberRef, Timestamp)>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One change to a pack, on top of what the board says of the task.
enum Change<'a> {
    Checkpoint(Cleaned, TeamMemberName),
    Derived(Vec<TeamProgressItem>),
    AfterRun(Option<&'a str>),
}

impl Team {
    /// The pack as kept (part A's `team_handoffs`).
    async fn stored_handoff(&self, job: &str) -> Option<TeamHandoff> {
        crate::teams::data::handoff(&self.store, job)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(job, code = %error.code, "cannot read a handoff pack");
                None
            })
    }

    /// Keeps the pack; one that cannot be kept is logged, and the next change tries again.
    async fn keep_handoff(&self, pack: &TeamHandoff) {
        if let Err(error) = crate::teams::data::save_handoff(&self.store, pack).await {
            tracing::warn!(job = pack.job, code = %error.code, "could not keep a handoff pack");
        }
    }

    /// Forgets what a deleted task's pack kept in memory; the store deletes the pack with the
    /// task.
    pub(in crate::team) fn forget_handoff(&self, job: &str) {
        lock(&self.roles.packs.done_by).remove(job);
    }

    /// The task's pack: as kept, or made from the board before anything was kept. `None` for
    /// a task the daemon does not have and one of no team.
    pub(in crate::team) async fn handoff(&self, job: &str) -> Option<TeamHandoff> {
        if !self.is_team_task(job) {
            return None;
        }
        if let Some(pack) = self.stored_handoff(job).await {
            return Some(pack);
        }
        let kind = self.session_kind(job).await;
        let board = self.board();
        let entry = board.get(job)?;
        Some(fresh(entry, kind))
    }

    /// A member's `checkpoint` by `by`: `progress` and `open_questions` replace what the pack
    /// had, `decisions` are added to it (the oldest go past [`MAX_DECISIONS`]), each line that
    /// looks like a secret left out. Answers with the pack as kept and how many lines were
    /// left out; the summary is the tool's (`checkpoint.rs`).
    pub(in crate::team) async fn apply_checkpoint(
        &self,
        job: &str,
        checkpoint: &Checkpoint,
        by: TeamMemberName,
    ) -> Result<(TeamHandoff, usize), String> {
        let (cleaned, removed) = checkpoint.cleaned()?;
        let pack = self
            .change_handoff(job, Change::Checkpoint(cleaned, by))
            .await?;
        Ok((pack, removed))
    }

    fn is_team_task(&self, job: &str) -> bool {
        self.board()
            .get(job)
            .is_some_and(|entry| team_of(&entry.job).is_some())
    }

    /// After a run ended, or `team.report` read git again: the branch, its files, the
    /// conversation and, given one, the start of the report, as the board has them now.
    /// Nothing for a task of no team.
    pub(in crate::team) async fn handoff_after_run(&self, job: &str, report: Option<&str>) {
        if !self.is_team_task(job) {
            return;
        }
        if let Err(error) = self.change_handoff(job, Change::AfterRun(report)).await {
            tracing::warn!(job, error, "could not refresh a task's handoff pack");
        }
    }

    /// The member's own to-do list (`TodoWrite`, Codex's `todo_list`) as the pack's checklist,
    /// for members that do not check in. Nothing once a member did (its own list stays), and
    /// nothing for a task of no team.
    pub(in crate::team) async fn handoff_derived(
        &self,
        job: &str,
        todos: &[(String, TeamProgressState)],
    ) {
        if !self.is_team_task(job) {
            return;
        }
        let items = todos
            .iter()
            .filter_map(|(text, state)| {
                let text = clean_item(text)?;
                Some(TeamProgressItem {
                    text,
                    state: *state,
                })
            })
            .take(MAX_PROGRESS_ITEMS)
            .collect();
        if let Err(error) = self.change_handoff(job, Change::Derived(items)).await {
            tracing::warn!(job, error, "could not keep a task's to-do list in its pack");
        }
    }

    /// Who finished which item when, for `handoff_view`.
    pub(in crate::team) fn done_marks(&self, job: &str) -> DoneMarks {
        lock(&self.roles.packs.done_by)
            .get(job)
            .cloned()
            .unwrap_or_default()
    }

    /// Applies `change` to the task's pack (the kept one, or a fresh one) and what the board
    /// says now; when that changed anything, the revision goes up, the pack is kept, the task's
    /// progress follows and the app is told.
    async fn change_handoff(&self, job: &str, change: Change<'_>) -> Result<TeamHandoff, String> {
        let _writing = self.roles.packs.writing.lock().await;
        let kind = self.session_kind(job).await;
        let stored = self.stored_handoff(job).await;
        let now = Timestamp::now();
        let (mut pack, before, by, progress) = {
            let board = self.board();
            let entry = board
                .get(job)
                .filter(|entry| team_of(&entry.job).is_some())
                .ok_or("this task is not in a team")?;
            let mut pack = stored.unwrap_or_else(|| fresh(entry, kind));
            let before = pack.clone();
            refresh(&mut pack, entry, kind);
            let by = match change {
                Change::Checkpoint(cleaned, by) => {
                    if let Some(progress) = cleaned.progress {
                        pack.progress = progress;
                    }
                    if let Some(questions) = cleaned.open_questions {
                        pack.open_questions = questions;
                    }
                    pack.decisions.extend(cleaned.decisions);
                    let extra = pack.decisions.len().saturating_sub(MAX_DECISIONS);
                    pack.decisions.drain(..extra);
                    pack.source = TeamHandoffSource::Checkpoint;
                    pack.updated_by = Some(by.clone());
                    Some(by.worker)
                }
                Change::Derived(items) => {
                    let has_checked_in =
                        pack.source == TeamHandoffSource::Checkpoint && pack.updated_by.is_some();
                    let member = member_of(entry);
                    if !has_checked_in && !(items.is_empty() && pack.progress.is_empty()) {
                        pack.progress = items;
                        pack.source = TeamHandoffSource::Derived;
                        pack.updated_by.clone_from(&member);
                    }
                    member.map(|member| member.worker)
                }
                Change::AfterRun(report) => {
                    if let Some(report) = report.filter(|report| is_report(report)) {
                        pack.last_report = report_text(report);
                    }
                    None
                }
            };
            let progress = entry.job.place.as_ref().and_then(|place| place.progress);
            (pack, before, by, progress)
        };
        if pack == before {
            return Ok(pack);
        }
        pack.revision = pack.revision.saturating_add(1);
        pack.updated_at = Some(now);
        fit(&mut pack)?;
        if let Some(by) = &by {
            self.mark_done(job, &before.progress, &pack.progress, by, now);
        }
        self.keep_handoff(&pack).await;
        let count = progress_count(&pack.progress);
        if count != progress {
            self.change(job, true, |entry| {
                if let Some(place) = entry.job.place.as_mut() {
                    place.progress = count;
                }
            })
            .await;
        }
        self.events
            .publish(Event::TeamHandoff(Box::new(pack.clone())));
        Ok(pack)
    }

    /// Notes who finished the items that are done now and were not before.
    fn mark_done(
        &self,
        job: &str,
        before: &[TeamProgressItem],
        after: &[TeamProgressItem],
        by: &TeamMemberRef,
        at: Timestamp,
    ) {
        let is_done = |item: &&TeamProgressItem| item.state == TeamProgressState::Done;
        let was_done: HashSet<&str> = before
            .iter()
            .filter(is_done)
            .map(|item| item.text.as_str())
            .collect();
        let mut all = lock(&self.roles.packs.done_by);
        let marks = all.entry(job.to_owned()).or_default();
        for item in after.iter().filter(is_done) {
            if !was_done.contains(item.text.as_str()) {
                marks
                    .entry(item.text.clone())
                    .or_insert_with(|| (by.clone(), at));
            }
        }
        marks.retain(|text, _| after.iter().filter(is_done).any(|item| item.text == *text));
    }

    /// The kind of member that can take up the task's conversation: an account's, or its
    /// agent's kind.
    async fn session_kind(&self, job: &str) -> Option<TeamWorkerKind> {
        let agent = match self.board().get(job)?.worker() {
            Worker::Account(_) => return Some(TeamWorkerKind::Account),
            Worker::Agent(agent) => agent.to_owned(),
        };
        self.store
            .call(|store| store.list_host_agents())
            .await
            .ok()?
            .into_iter()
            .find(|record| record.id == agent)
            .and_then(super::super::agents::Agent::from_record)
            .map(|found| worker_kind(found.kind))
    }
}

/// The pack before anything was kept: what the board knows of the task.
fn fresh(entry: &Entry, kind: Option<TeamWorkerKind>) -> TeamHandoff {
    let mut pack = TeamHandoff {
        job: entry.job.id.clone(),
        goal: String::new(),
        criteria: None,
        progress: Vec::new(),
        decisions: Vec::new(),
        open_questions: Vec::new(),
        files: Vec::new(),
        branch: String::new(),
        base: None,
        last_report: None,
        session: None,
        session_kind: None,
        source: TeamHandoffSource::Checkpoint,
        revision: 0,
        updated_at: None,
        updated_by: None,
    };
    refresh(&mut pack, entry, kind);
    pack
}

/// What the pack takes from the board: the task's title and criteria, its branch and what git
/// last said changed on it, the conversation, and its report until a run left one here.
fn refresh(pack: &mut TeamHandoff, entry: &Entry, kind: Option<TeamWorkerKind>) {
    pack.goal = secrets::strip(entry.job.title.trim()).0;
    pack.criteria = entry
        .order
        .criteria
        .as_deref()
        .map(|criteria| secrets::strip(criteria.trim()).0)
        .filter(|criteria| !criteria.trim().is_empty());
    if let Some(outcome) = &entry.outcome {
        pack.files.clone_from(&outcome.files);
    }
    pack.branch.clone_from(&entry.job.branch);
    pack.base = if entry.base.is_empty() {
        entry.order.base_ref.clone()
    } else {
        Some(entry.base.clone())
    };
    pack.session.clone_from(&entry.session);
    pack.session_kind = pack.session.as_ref().and(kind);
    if pack.last_report.is_none() {
        pack.last_report = entry.job.summary.as_deref().and_then(report_text);
    }
}

/// The task's member now, as the protocol names it.
pub(in crate::team) fn member_of(entry: &Entry) -> Option<TeamMemberName> {
    super::super::finish::worker_key(entry).map(|worker| TeamMemberName {
        worker: (&worker).into(),
        name: entry.job.helper_name.clone(),
    })
}

/// Done and all items, for `TeamJobPlace::progress`; `None` without a checklist.
pub(in crate::team) fn progress_count(items: &[TeamProgressItem]) -> Option<TeamProgressCount> {
    let total = u32::try_from(items.len()).unwrap_or(u32::MAX);
    let done = items
        .iter()
        .filter(|item| item.state == TeamProgressState::Done)
        .count();
    (total > 0).then(|| TeamProgressCount {
        done: u32::try_from(done).unwrap_or(u32::MAX),
        total,
    })
}

/// Whether a run's last words are a report, not Claude Code saying it hit a limit or lost
/// its sign-in.
fn is_report(report: &str) -> bool {
    !report.trim().is_empty() && super::super::cause::of_claude_line("", report).is_none()
}

/// A report as a pack keeps it: without secret lines, its head and tail within
/// [`MAX_PACK_REPORT_BYTES`].
fn report_text(report: &str) -> Option<String> {
    let (text, _) = secrets::strip(report.trim());
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.len() <= MAX_PACK_REPORT_BYTES {
        return Some(text.to_owned());
    }
    let marker = "\n\n[… the middle of the report is left out …]\n\n";
    let room = MAX_PACK_REPORT_BYTES - marker.len();
    let head = floor(text, room * 2 / 3);
    let tail = ceil(text, text.len() - (room - head.len()));
    Some(format!("{head}{marker}{tail}"))
}

/// The longest start of `text` of at most `bytes`.
fn floor(text: &str, bytes: usize) -> &str {
    let mut end = bytes.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// `text` from the first character boundary at or after `from`.
fn ceil(text: &str, from: usize) -> &str {
    let mut start = from.min(text.len());
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// One checklist item, decision or question as a pack keeps it: without secret lines and
/// surrounding space, at most [`MAX_HANDOFF_ITEM_CHARS`]; `None` when nothing is left.
fn clean_item(text: &str) -> Option<String> {
    let (text, _) = secrets::strip(text);
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.chars().count() <= MAX_HANDOFF_ITEM_CHARS {
        return Some(text.to_owned());
    }
    let mut cut: String = text.chars().take(MAX_HANDOFF_ITEM_CHARS - 1).collect();
    cut.push('…');
    Some(cut)
}

/// Makes the pack fit [`MAX_PACK_BYTES`]: the oldest decisions go first, then the files from
/// the end of the list, then the report. A checklist and questions too long by themselves are
/// refused.
fn fit(pack: &mut TeamHandoff) -> Result<(), String> {
    let mut over = json_len(pack).saturating_sub(MAX_PACK_BYTES);
    while over > 0 && !pack.decisions.is_empty() {
        let gone: TeamDecision = pack.decisions.remove(0);
        over = over.saturating_sub(json_len(&gone) + 1);
    }
    while over > 0 {
        let Some(gone) = pack.files.pop() else { break };
        over = over.saturating_sub(json_len(&gone) + 1);
    }
    if over > 0 {
        pack.last_report = None;
    }
    if json_len(pack) > MAX_PACK_BYTES {
        return Err(format!(
            "the handoff pack would be larger than {} KiB; keep the checklist and the questions shorter",
            MAX_PACK_BYTES / 1024
        ));
    }
    Ok(())
}

fn json_len<T: serde::Serialize>(value: &T) -> usize {
    serde_json::to_vec(value).map_or(usize::MAX, |bytes| bytes.len())
}

fn worker_kind(kind: HostAgentKind) -> TeamWorkerKind {
    match kind {
        HostAgentKind::Codex => TeamWorkerKind::Codex,
        HostAgentKind::ClaudeCode => TeamWorkerKind::ClaudeCode,
        HostAgentKind::Gemini => TeamWorkerKind::Gemini,
        HostAgentKind::Antigravity => TeamWorkerKind::Antigravity,
        HostAgentKind::Custom => TeamWorkerKind::Custom,
        HostAgentKind::Cli => TeamWorkerKind::Cli,
    }
}

/// A transcript item's to-do list: what `TodoWrite` and Codex's `todo_list` become as the
/// live readers parse them (`live/claude.rs`, `live/codex.rs`).
pub(in crate::team) fn todos_of_item(
    item: &TeamJobItem,
) -> Option<Vec<(String, TeamProgressState)>> {
    let TeamJobItem::Todos { items } = item else {
        return None;
    };
    Some(
        items
            .iter()
            .map(|todo| {
                let state = match todo.status {
                    TeamTodoStatus::Completed => TeamProgressState::Done,
                    TeamTodoStatus::InProgress => TeamProgressState::Doing,
                    TeamTodoStatus::Pending => TeamProgressState::Todo,
                };
                (todo.content.clone(), state)
            })
            .take(MAX_PROGRESS_ITEMS)
            .collect(),
    )
}

#[cfg(test)]
#[path = "pack_tests.rs"]
pub(in crate::team) mod tests;
