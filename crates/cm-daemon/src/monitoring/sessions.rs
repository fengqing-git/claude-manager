//! A monitored account's Claude sessions as the hook describes them, and what of it to report:
//! a session's state only when it changes, so a run of edits is one `session.working`.
//!
//! The hook's lines can arrive out of order (most hooks run in the background), so a line
//! older than the last one applied to its session changes nothing, and neither does a late
//! line of a session that ended. A session resumed later (`claude --resume` keeps its id)
//! starts again. The account's terminal sessions running `claude` are followed too: one whose
//! hook stays silent past the grace means reporting is interrupted, and when one closes, the
//! Claude session it ran ends. Only a session that starts in a terminal's folder while the
//! terminal waits for one is taken as its own; others (`claude -p` in a shell, scripts) are
//! never ended for a terminal closing, and end when nothing is heard from them for a long time.
//!
//! The chat plugin `cm` writes the same lines as the hook (`docs/monitoring-usage.md`), and
//! the hook is preferred: `cm` can miss events another plugin keeps from it. So `cm`'s lines
//! about a session count only while the hook has written nothing about it (when the
//! organization's managed settings switch the hook off, say). When the hook's first lines come
//! after some of `cm`'s, its copies of those (timed later, as it runs in the background) are
//! taken as already reported rather than moving the session back to an earlier state.
//!
//! What `cm` alone sees of the API's safeguards (a turn they ended, Claude Code's own switch of
//! the model) has no copy in the hook's lines, so it counts whoever writes about the session.
//! Each one is reported and changes nothing of the session's state.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_instance::{
    HookEvent, HookKind, HookLine, LineSource, RefusalLine, RefusalSignal, SessionAccount,
};
use cm_model::SessionId;
use jiff::Timestamp;
use tokio::time::Instant;

use super::event::{Activity, EventType, Reason, Report};

const MAX_SESSIONS: usize = 256;
const RECENTLY_ENDED: usize = 64;
/// Sessions the hook wrote about that are remembered, the least recently heard from going
/// first.
const HOOKED: usize = MAX_SESSIONS + RECENTLY_ENDED;
/// `cm`'s lines a session keeps for the hook's copies of them to match.
const MAX_ECHOES: usize = 32;
/// The hook's copy of a line is timed at most this far from `cm`'s (by Linux's clock).
const ECHO_LAG_MS: i64 = 10_000;
/// After a terminal closes, the hook gets this long to report its Claude session ended.
pub(crate) const CLOSE_GRACE: Duration = Duration::from_secs(5);
/// A session no terminal holds ends once nothing was heard from it for this long (killed
/// without its end hook, say); if it was only idle, its next line starts it again.
pub(crate) const SILENT_SESSION: Duration = Duration::from_secs(12 * 60 * 60);
/// A line of an ended session this much newer than its end (by Linux's clock) belongs to
/// the session resumed; anything closer is a hook that finished late.
const RESUMED_AFTER_MS: i64 = 5_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Started,
    Working(Activity),
    Waiting(Reason),
    Idle,
}

struct Session {
    project: Option<String>,
    phase: Phase,
    /// The newest line applied, by Linux's clock.
    last_at: i64,
    /// When a line last mentioned it.
    heard: Instant,
    /// `cm`'s lines while the hook has written nothing about the session, which the hook's
    /// copies match once it does.
    from_cm: VecDeque<Echo>,
}

/// A line `cm` wrote about a session.
#[derive(Clone, Copy)]
struct Echo {
    event: HookEvent,
    kind: Option<HookKind>,
    at_ms: i64,
}

impl Session {
    fn remember(&mut self, line: &HookLine) {
        if self.from_cm.len() == MAX_ECHOES {
            self.from_cm.pop_front();
        }
        self.from_cm.push_back(Echo {
            event: line.event,
            kind: line.kind,
            at_ms: line.at_ms,
        });
    }

    /// Whether the hook's `line` is its copy of one of `cm`'s, which counts once.
    fn is_echo(&mut self, line: &HookLine) -> bool {
        let oldest = line.at_ms.saturating_sub(ECHO_LAG_MS);
        self.from_cm.retain(|echo| echo.at_ms >= oldest);
        let found = self
            .from_cm
            .iter()
            .position(|echo| echo.event == line.event && echo.kind == line.kind);
        found.is_some_and(|index| self.from_cm.remove(index).is_some())
    }
}

struct Terminal {
    /// The last component of its folder, which its Claude session's hook reports too.
    folder: Option<String>,
    opened: Instant,
    /// While it waits for its Claude session: when its hook counts as silent.
    deadline: Option<Instant>,
    claude: Option<Bound>,
    closed: Option<Instant>,
}

/// The Claude session a terminal runs.
struct Bound {
    session: String,
    /// It started in another folder (a worktree, say), so one that starts in the terminal's
    /// own folder before `until` is taken instead.
    is_guess: bool,
    until: Instant,
}

pub(crate) struct Tracker {
    grace: Duration,
    sessions: HashMap<String, Session>,
    /// Recently ended sessions and when they ended, by Linux's clock.
    ended: VecDeque<(String, i64)>,
    terminals: HashMap<SessionId, Terminal>,
    is_interrupted: bool,
    /// Sessions the hook wrote a line about, the most recently heard from last.
    hooked: VecDeque<String>,
}

impl Tracker {
    pub(crate) fn new(grace: Duration) -> Self {
        Self {
            grace,
            sessions: HashMap::new(),
            ended: VecDeque::new(),
            terminals: HashMap::new(),
            is_interrupted: false,
            hooked: VecDeque::new(),
        }
    }

    /// What `line` changes, reported as happening at `at`. `cm`'s lines about a session the
    /// hook wrote about change nothing.
    pub(crate) fn line(&mut self, line: &HookLine, at: Timestamp, now: Instant) -> Vec<Report> {
        let mut reports: Vec<Report> = self.resumed().into_iter().collect();
        match line.source {
            LineSource::Hook => self.heard_from_hook(&line.session),
            LineSource::Cm if self.hooked.contains(&line.session) => {
                if let Some(session) = self.sessions.get_mut(&line.session) {
                    session.heard = now;
                }
                return reports;
            }
            LineSource::Cm => {}
        }
        let is_start = line.event == HookEvent::SessionStart;
        if !self.counts(&line.session, is_start, line.at_ms) {
            return reports;
        }
        if line.event == HookEvent::SessionEnd {
            if let Some(ended) = self.end(&line.session, line.at_ms, now) {
                reports.push(ended.at(at));
            }
            return reports;
        }
        reports.extend(self.open(&line.session, line.project.as_deref(), line.at_ms, at, now));
        // Claude Desktop's sessions run in no terminal.
        if is_start && !matches!(line.account, SessionAccount::Desktop(_)) {
            self.bind(&line.session, line.project.as_deref(), now);
        }
        let Some(session) = self.sessions.get_mut(&line.session) else {
            return reports;
        };
        session.heard = now;
        match line.source {
            LineSource::Cm => session.remember(line),
            LineSource::Hook if session.is_echo(line) => {
                session.last_at = session.last_at.max(line.at_ms);
                return reports;
            }
            LineSource::Hook => {}
        }
        if line.at_ms < session.last_at {
            return reports;
        }
        session.last_at = line.at_ms;
        if let Some(next) = next_phase(session.phase, line.event, line.kind)
            && next != session.phase
        {
            session.phase = next;
            reports.push(phase_report(next, &line.session, session.project.as_deref()).at(at));
        }
        reports
    }

    /// The API's safeguards stopped Claude in the session, or may have: reported each time, as
    /// happening at `at`, without changing the session's state. As with any line, a session not
    /// heard of starts, and a late line of one that ended counts for nothing.
    pub(crate) fn refusal(
        &mut self,
        line: &RefusalLine,
        at: Timestamp,
        now: Instant,
    ) -> Vec<Report> {
        let mut reports: Vec<Report> = self.resumed().into_iter().collect();
        if !self.counts(&line.session, false, line.at_ms) {
            return reports;
        }
        reports.extend(self.open(&line.session, line.project.as_deref(), line.at_ms, at, now));
        let Some(session) = self.sessions.get_mut(&line.session) else {
            return reports;
        };
        session.heard = now;
        let (kind, category) = match &line.signal {
            RefusalSignal::Refused { category } => (EventType::SessionRefused, category.as_deref()),
            RefusalSignal::Suspected => (EventType::SessionRefusalSuspected, None),
        };
        reports.push(
            Report::about(kind, Some(&line.session), session.project.as_deref())
                .with_category(category)
                .at(at),
        );
        reports
    }

    /// Whether a line about `session` timed `at_ms` counts: any but a late one of a session
    /// that ended. One that counts for an ended session (its start, or a line well after its
    /// end) resumes it.
    fn counts(&mut self, session: &str, is_start: bool, at_ms: i64) -> bool {
        let Some(index) = self.ended.iter().position(|(id, _)| id == session) else {
            return true;
        };
        let ended_at = self.ended[index].1;
        if !is_start && at_ms <= ended_at.saturating_add(RESUMED_AFTER_MS) {
            return false;
        }
        self.ended.remove(index);
        true
    }

    /// Starts following `session` unless it is open: `session.started`, after making room.
    fn open(
        &mut self,
        session: &str,
        project: Option<&str>,
        at_ms: i64,
        at: Timestamp,
        now: Instant,
    ) -> Vec<Report> {
        if self.sessions.contains_key(session) {
            return Vec::new();
        }
        let mut reports = Vec::new();
        if self.sessions.len() >= MAX_SESSIONS {
            reports.extend(self.end_quietest(now));
        }
        self.sessions.insert(
            session.to_owned(),
            Session {
                project: project.map(str::to_owned),
                phase: Phase::Started,
                last_at: at_ms,
                heard: now,
                from_cm: VecDeque::new(),
            },
        );
        reports.push(Report::about(EventType::SessionStarted, Some(session), project).at(at));
        reports
    }

    /// `cm` read the session's usage: the session and the reporting go on.
    pub(crate) fn usage(&mut self, session: &str, now: Instant) -> Option<Report> {
        if let Some(open) = self.sessions.get_mut(session) {
            open.heard = now;
        }
        self.resumed()
    }

    fn heard_from_hook(&mut self, session: &str) {
        if let Some(index) = self.hooked.iter().position(|id| id == session) {
            if index + 1 == self.hooked.len() {
                return;
            }
            self.hooked.remove(index);
        } else if self.hooked.len() == HOOKED {
            self.hooked.pop_front();
        }
        self.hooked.push_back(session.to_owned());
    }

    /// A terminal session running `claude` opened in `folder`.
    pub(crate) fn terminal_opened(&mut self, id: SessionId, folder: &str, now: Instant) {
        let folder = std::path::Path::new(folder)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned());
        self.terminals.insert(
            id,
            Terminal {
                folder,
                opened: now,
                deadline: Some(now + self.grace),
                claude: None,
                closed: None,
            },
        );
    }

    pub(crate) fn terminal_closed(&mut self, id: SessionId, now: Instant) {
        let Some(terminal) = self.terminals.get_mut(&id) else {
            return;
        };
        if terminal.claude.is_some() {
            terminal.closed = Some(now);
            terminal.deadline = None;
        } else {
            self.terminals.remove(&id);
        }
    }

    /// Terminals whose hook stayed silent, Claude sessions whose terminal closed without
    /// them saying so, and sessions silent for too long. While Claude Code is still being
    /// set up, silence is expected. `wall_ms` is now by the wall clock.
    pub(crate) fn tick(&mut self, now: Instant, wall_ms: i64, is_setting_up: bool) -> Vec<Report> {
        let mut reports = Vec::new();
        let mut silent = None;
        let mut ended = Vec::new();
        self.terminals.retain(|_, terminal| {
            if let Some(closed) = terminal.closed {
                if now >= closed + CLOSE_GRACE {
                    ended.extend(terminal.claude.take().map(|bound| bound.session));
                    return false;
                }
                return true;
            }
            if terminal.deadline.is_some_and(|deadline| now >= deadline) {
                if is_setting_up {
                    terminal.deadline = Some(now + self.grace);
                } else {
                    terminal.deadline = None;
                    silent.get_or_insert(terminal.folder.clone());
                }
            }
            true
        });
        for session in ended {
            // Its hooks still in flight are older than now.
            let ended_at = self
                .sessions
                .get(&session)
                .map_or(wall_ms, |open| open.last_at.max(wall_ms));
            reports.extend(self.end(&session, ended_at, now));
        }
        let quiet: Vec<String> = self
            .sessions
            .iter()
            .filter(|(id, session)| now >= session.heard + SILENT_SESSION && !self.is_held(id))
            .map(|(id, _)| id.clone())
            .collect();
        for session in quiet {
            reports.extend(self.end_unheard(&session, now));
        }
        if let Some(folder) = silent
            && let Some(interrupted) = self.interrupted(folder.as_deref())
        {
            reports.push(interrupted);
        }
        reports
    }

    pub(crate) fn is_open(&self, session: &str) -> bool {
        self.sessions.contains_key(session)
    }

    /// `session` goes on as another seat's: it ends for this one, and its next line starts it
    /// again.
    pub(crate) fn hand_over(&mut self, session: &str) -> Option<Report> {
        self.leave_terminal(session, Instant::now());
        let handed = self.sessions.remove(session)?;
        Some(Report::about(
            EventType::SessionEnded,
            Some(session),
            handed.project.as_deref(),
        ))
    }

    /// Reporting stopped (the hook went silent or its files changed); said once until resumed.
    pub(crate) fn interrupted(&mut self, project: Option<&str>) -> Option<Report> {
        if self.is_interrupted {
            return None;
        }
        self.is_interrupted = true;
        Some(Report::about(
            EventType::ReportingInterrupted,
            None,
            project,
        ))
    }

    pub(crate) fn resumed(&mut self) -> Option<Report> {
        std::mem::take(&mut self.is_interrupted).then(|| Report::new(EventType::ReportingResumed))
    }

    /// Linux went away or monitoring stops: every open session ends.
    pub(crate) fn end_all(&mut self, wall_ms: i64, now: Instant) -> Vec<Report> {
        let open: Vec<String> = self.sessions.keys().cloned().collect();
        let reports = open
            .iter()
            .filter_map(|session| self.end(session, wall_ms, now))
            .collect();
        self.terminals.clear();
        self.is_interrupted = false;
        reports
    }

    /// Ends `session` as of `ended_at` (Linux's clock). A terminal it ran in waits for the
    /// next one, as after `/clear`.
    fn end(&mut self, session: &str, ended_at: i64, now: Instant) -> Option<Report> {
        if self.ended.len() == RECENTLY_ENDED {
            self.ended.pop_front();
        }
        self.ended.push_back((session.to_owned(), ended_at));
        self.leave_terminal(session, now);
        let ended = self.sessions.remove(session)?;
        Some(Report::about(
            EventType::SessionEnded,
            Some(session),
            ended.project.as_deref(),
        ))
    }

    fn leave_terminal(&mut self, session: &str, now: Instant) {
        for terminal in self.terminals.values_mut() {
            if terminal
                .claude
                .as_ref()
                .is_some_and(|bound| bound.session == session)
            {
                terminal.claude = None;
                if terminal.closed.is_none() {
                    terminal.deadline = Some(now + self.grace);
                }
            }
        }
    }

    /// Ends a session nothing was heard from; any later line starts it again.
    fn end_unheard(&mut self, session: &str, now: Instant) -> Option<Report> {
        let last_at = self.sessions.get(session)?.last_at;
        self.end(session, last_at, now)
    }

    /// Makes room: the session heard from least recently ends, one no open terminal holds
    /// first.
    fn end_quietest(&mut self, now: Instant) -> Option<Report> {
        let quietest = self
            .sessions
            .iter()
            .min_by_key(|(id, session)| (self.is_held(id), session.heard))
            .map(|(id, _)| id.clone())?;
        self.end_unheard(&quietest, now)
    }

    fn is_held(&self, session: &str) -> bool {
        self.terminals.values().any(|terminal| {
            terminal.closed.is_none()
                && terminal
                    .claude
                    .as_ref()
                    .is_some_and(|bound| bound.session == session)
        })
    }

    /// Ties a session that just started to the terminal waiting for it: one in its folder
    /// (even if a session from elsewhere was guessed for it meanwhile), else the oldest one
    /// waiting, as a guess.
    fn bind(&mut self, session: &str, project: Option<&str>, now: Instant) {
        let is_bound = self.terminals.values().any(|terminal| {
            terminal
                .claude
                .as_ref()
                .is_some_and(|bound| bound.session == session)
        });
        if is_bound {
            return;
        }
        let is_waiting = |terminal: &Terminal| {
            terminal.closed.is_none() && terminal.claude.is_none() && terminal.deadline.is_some()
        };
        let is_guessed = |terminal: &Terminal| {
            terminal.closed.is_none()
                && terminal
                    .claude
                    .as_ref()
                    .is_some_and(|bound| bound.is_guess && now < bound.until)
        };
        let in_folder = self
            .terminals
            .values_mut()
            .filter(|terminal| {
                terminal.folder.as_deref() == project
                    && (is_waiting(terminal) || is_guessed(terminal))
            })
            .min_by_key(|terminal| terminal.opened);
        let (terminal, is_guess) = match in_folder {
            Some(terminal) => (terminal, false),
            None => match self
                .terminals
                .values_mut()
                .filter(|terminal| is_waiting(terminal))
                .min_by_key(|terminal| terminal.opened)
            {
                Some(terminal) => (terminal, true),
                None => return,
            },
        };
        let until = terminal.deadline.unwrap_or(now);
        terminal.claude = Some(Bound {
            session: session.to_owned(),
            is_guess,
            until,
        });
        terminal.deadline = None;
    }
}

fn next_phase(current: Phase, event: HookEvent, kind: Option<HookKind>) -> Option<Phase> {
    match event {
        HookEvent::UserPromptSubmit => Some(Phase::Working(Activity::Thinking)),
        HookEvent::PreToolUse => Some(match kind {
            Some(HookKind::Question) => Phase::Waiting(Reason::Question),
            kind => Phase::Working(activity(kind)),
        }),
        // A finished tool only says the wait for the person is over.
        HookEvent::PostToolUse | HookEvent::PostToolUseFailure => {
            matches!(current, Phase::Waiting(_)).then(|| Phase::Working(activity(kind)))
        }
        HookEvent::PermissionRequest => Some(Phase::Waiting(match kind {
            Some(HookKind::Question) => Reason::Question,
            _ => Reason::Permission,
        })),
        HookEvent::Notification => match kind {
            Some(HookKind::Permission) => Some(Phase::Waiting(Reason::Permission)),
            Some(HookKind::Question) => Some(Phase::Waiting(Reason::Question)),
            Some(HookKind::Idle) => Some(Phase::Idle),
            _ => None,
        },
        HookEvent::Stop | HookEvent::StopFailure => Some(Phase::Idle),
        HookEvent::SessionStart | HookEvent::SessionEnd => None,
    }
}

fn activity(kind: Option<HookKind>) -> Activity {
    match kind {
        Some(HookKind::Editing) => Activity::Editing,
        Some(HookKind::Running) => Activity::Running,
        Some(HookKind::Reading) => Activity::Reading,
        Some(HookKind::Browsing) => Activity::Browsing,
        Some(HookKind::Delegating) => Activity::Delegating,
        Some(HookKind::Question | HookKind::Permission) => Activity::Thinking,
        Some(HookKind::Other | HookKind::Idle) | None => Activity::Other,
    }
}

fn phase_report(phase: Phase, session: &str, project: Option<&str>) -> Report {
    match phase {
        Phase::Started => Report::about(EventType::SessionStarted, Some(session), project),
        Phase::Working(activity) => {
            Report::about(EventType::SessionWorking, Some(session), project).with_activity(activity)
        }
        Phase::Waiting(reason) => {
            Report::about(EventType::SessionWaiting, Some(session), project).with_reason(reason)
        }
        Phase::Idle => Report::about(EventType::SessionIdle, Some(session), project),
    }
}

#[cfg(test)]
mod tests;
