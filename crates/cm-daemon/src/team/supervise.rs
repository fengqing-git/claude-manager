//! Following a helper while it works (`claude -p` in an account's Linux, or an agent on this
//! computer): its output, the pause that waits for the step under way, cancelling, going
//! quiet for too long and the daemon stopping; then the state it reached.

use std::time::Duration;

use cm_proto::{ExitStatus, Signal, TeamJobItem, TeamJobState, TeamOutputStream};
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::Team;
use super::board::Wish;
use super::cause;
use super::input::{Heard, Input};
use super::limits::PAUSE_GRACE;
use super::lines::Lines;
use super::linux::Process;
use super::live::bound;
use super::live::feed::Feed;
use super::note::Note;
use super::output::Parser;
use super::runner::{Doer, Ended, Stop, Task};
use super::stream::{Piece, Said};
use super::watchdog::{Quiet, watchdog};
use crate::runtime::{SessionInput, SessionOutput};

/// How long an interrupted helper may take to end before it is killed.
const INTERRUPT_GRACE: Duration = Duration::from_secs(15);
const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);
const TERMINATE_GRACE: Duration = Duration::from_secs(5);
/// How long a killed program may take to report its end.
const EXIT_GRACE: Duration = Duration::from_secs(10);
const MAX_HOST_JOBS: usize = 5;
const MAX_STDERR: usize = 4096;
/// How often a step held back by the once-a-second limit is looked at again.
const STEP_CHECK_EVERY: Duration = Duration::from_millis(250);

/// What the run saw while the helper worked.
#[derive(Default)]
struct Seen {
    result: Option<(String, bool)>,
    has_session: bool,
    /// Only a run's first `init` counts: a helper cannot flood the store with more.
    is_started: bool,
    stop: Option<Stop>,
    pause: Option<Pause>,
    host_jobs: Vec<(String, bool)>,
    is_account_stopped: bool,
    exit: Option<ExitStatus>,
    /// The start of what it wrote to stderr, only to tell why it failed.
    stderr: Vec<u8>,
    /// The latest report: an error the program ends with after it does not undo the work.
    report: Option<String>,
    /// What went wrong after the report, when something did.
    error_after_report: Option<String>,
    /// Ended by Claude Manager: it reported but did not end, or went quiet for too long.
    vanished: Option<Vanished>,
    /// Its Claude Code started without these servers it needs: ended before it worked.
    tools_missing: Option<Vec<String>>,
}

/// Why a run was ended for a helper that stopped answering.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Vanished {
    /// It reported, then its program did not end.
    AfterReport,
    /// No output for `minutes`, the quiet it was allowed, during `step` or between steps.
    Quiet { minutes: u64, step: Option<String> },
}

struct Pause {
    /// When the step under way is cut short.
    force_at: Instant,
    /// The step that was under way when the pause could not wait any longer.
    forced: Option<String>,
    is_interrupted: bool,
    /// The helper had reported when it was interrupted: what it ends with is its outcome.
    was_reported: bool,
}

pub(super) async fn supervise(
    team: &Team,
    id: &str,
    task: &Task,
    mut process: Process,
    feed: Feed,
    mut reader: Parser,
    wish: &mut watch::Receiver<Wish>,
) -> Ended {
    // A custom agent goes on by running its task again, without a conversation.
    let mut seen = Seen {
        has_session: task.session.is_some() || task.can_rerun(),
        ..Seen::default()
    };
    let mut input = Input::start(team, id, &process, feed);
    let mut stderr_lines = Lines::default();
    let account_stopped = CancellationToken::new();
    if let Some(ending) = process.ending.take() {
        let stopped = account_stopped.clone();
        tokio::spawn(async move {
            if ending.await.is_ok() {
                stopped.cancel();
            }
        });
    }
    let mut escalate_at: Option<Instant> = None;
    let mut give_up_at: Option<Instant> = None;
    let limits = watchdog();
    let mut report_exit_at: Option<Instant> = None;
    let mut abandon_at: Option<Instant> = None;
    let mut quiet = Quiet::new();
    let mut next_liveness = Instant::now() + limits.liveness_every;
    // An account's run lives as long as the Linux it started in.
    let linux = match &task.doer {
        Doer::Account(helper) => Some((*helper, team.linux.running_since(*helper))),
        Doer::Agent(_) => None,
    };
    let mut is_wish_gone = false;
    let mut tick = tokio::time::interval(STEP_CHECK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // A wish made while the helper was starting counts too.
    let wished = *wish.borrow_and_update();
    on_wish(wished, &mut seen, &reader, &process, &mut escalate_at);
    if seen.stop.is_some()
        || seen
            .pause
            .as_ref()
            .is_some_and(|pause| pause.is_interrupted)
    {
        input.close(team, id);
    }
    loop {
        let force_at = seen
            .pause
            .as_ref()
            .filter(|pause| !pause.is_interrupted)
            .map(|pause| pause.force_at);
        let (linger_at, is_input_open) = (input.linger_at, input.is_open());
        let is_unattended = seen.stop.is_none()
            && seen.pause.is_none()
            && seen.vanished.is_none()
            && !seen.is_account_stopped;
        if report_exit_at.is_none() && is_unattended && !is_input_open && seen.report.is_some() {
            report_exit_at = Some(Instant::now() + limits.report_exit);
        }
        // Not while input lingers for messages: then the helper has nothing to say.
        let quiet_limit = quiet.limit(&limits, reader.is_mid_step());
        let quiet_at = (is_unattended && linger_at.is_none()).then(|| quiet.until(quiet_limit));
        tokio::select! {
            output = process.output.recv() => match output {
                Some(SessionOutput::Stdout(bytes)) => {
                    quiet.heard();
                    let said = reader.push(&bytes);
                    transcribe(team, id, &mut reader, &mut input).await;
                    for said in said {
                        let is_turn_end = matches!(said, Said::Finished { .. });
                        hear(team, id, said, &mut seen).await;
                        if is_turn_end {
                            input.turn_ended(team, id);
                        }
                    }
                    if seen.tools_missing.is_some() && seen.stop.is_none() && escalate_at.is_none() {
                        end_unanswering(&process, &mut escalate_at);
                        input.close(team, id);
                        tracing::info!(job = id, "a helper's Claude Code started without its tools; ending it");
                    }
                    // Not before its conversation started: interrupted while it signs in and
                    // checks its organization, Claude Code ends with nothing to go on from.
                    if seen.pause.as_ref().is_some_and(|pause| !pause.is_interrupted)
                        && !reader.is_mid_step()
                        && seen.has_session
                    {
                        input.close(team, id);
                        interrupt(&mut seen, &process, &mut escalate_at, None);
                    }
                }
                Some(SessionOutput::Stderr(bytes)) => {
                    quiet.heard();
                    let room = MAX_STDERR.saturating_sub(seen.stderr.len());
                    seen.stderr.extend_from_slice(&bytes[..bytes.len().min(room)]);
                    let mut lines = Vec::new();
                    stderr_lines.push(&bytes, |line| lines.push(stderr_item(line)));
                    if team.record(id, lines) {
                        team.flush_live(id).await;
                    }
                }
                Some(SessionOutput::Clipboard(_)) => {}
                Some(SessionOutput::Exit(status)) => {
                    seen.exit = Some(status);
                    let said = reader.end(status);
                    transcribe(team, id, &mut reader, &mut input).await;
                    if let Some(said) = said {
                        hear(team, id, said, &mut seen).await;
                    }
                    break;
                }
                None => break,
            },
            changed = wish.changed(), if !is_wish_gone => {
                let wished = match changed {
                    Ok(()) => *wish.borrow_and_update(),
                    Err(_) => {
                        is_wish_gone = true;
                        Wish::Cancel
                    }
                };
                on_wish(wished, &mut seen, &reader, &process, &mut escalate_at);
                if seen.stop.is_some() || seen.pause.as_ref().is_some_and(|pause| pause.is_interrupted) {
                    input.close(team, id);
                }
            }
            heard = input.next(), if is_input_open => match heard {
                Some(Heard::Steer(steer)) => input.write(team, id, task, steer).await,
                Some(Heard::Written { ids, is_written }) => {
                    input.written(team, id, &ids, is_written);
                }
                None => {}
            },
            () = until(linger_at) => input.close(team, id),
            () = until(force_at) => {
                let forced = team.job(id).and_then(|job| job.step);
                input.close(team, id);
                interrupt(&mut seen, &process, &mut escalate_at, forced);
            }
            () = until(escalate_at) => {
                let _ = process.input.try_send(SessionInput::Signal(Signal::Kill));
                process.terminate.cancel();
                escalate_at = None;
                give_up_at = Some(Instant::now() + EXIT_GRACE);
            }
            () = until(give_up_at) => break,
            () = account_stopped.cancelled(), if !seen.is_account_stopped => {
                seen.is_account_stopped = true;
                abandon_at.get_or_insert(Instant::now() + limits.account_gone);
            }
            // Its output never ended though the account did: the run is over.
            () = until(abandon_at) => break,
            () = until(report_exit_at) => {
                report_exit_at = None;
                seen.vanished = Some(Vanished::AfterReport);
                end_unanswering(&process, &mut escalate_at);
                input.close(team, id);
                tracing::info!(job = id, "a helper reported but did not end; ending it");
            }
            () = until(quiet_at) => {
                let is_mid_step = reader.is_mid_step();
                let minutes = quiet_limit.as_secs() / 60;
                let step = is_mid_step.then(|| team.job(id).and_then(|job| job.step)).flatten();
                seen.vanished = Some(Vanished::Quiet { minutes, step });
                end_unanswering(&process, &mut escalate_at);
                input.close(team, id);
                tracing::info!(job = id, minutes, is_mid_step, "a helper showed no output for too long; ending it");
            }
            _ = tick.tick() => {
                team.flush_step(id);
                team.flush_live(id).await;
                if let Some((helper, started)) = linux
                    && !seen.is_account_stopped
                    && Instant::now() >= next_liveness
                {
                    next_liveness = Instant::now() + limits.liveness_every;
                    // A Linux that stopped or started again has nothing of this run left.
                    if team.linux.running_since(helper) != started {
                        seen.is_account_stopped = true;
                        abandon_at.get_or_insert(Instant::now() + limits.account_gone);
                        tracing::info!(job = id, "the helper's Linux is not the one the run started in");
                    }
                }
            }
        }
    }
    team.flush_step(id);
    let rest = stderr_lines.take_rest();
    if !rest.is_empty() {
        team.record(id, [stderr_item(&rest)]);
    }
    let is_clean =
        seen.exit == Some(ExitStatus::Code(0)) && seen.stop.is_none() && seen.pause.is_none();
    input.end(team, id, is_clean);
    team.flush_live(id).await;
    let complaint = reader.complaint().map(str::to_owned);
    let (vanished, error_after_report, has_session) = (
        seen.vanished.clone(),
        seen.error_after_report.clone(),
        seen.has_session,
    );
    let mut ended = decide(task, seen, complaint.as_deref());
    if let Some(error) = error_after_report {
        tracing::info!(
            job = id,
            "a helper's program ended with an error after it reported"
        );
        team.record(id, [stderr_item(error.as_bytes())]);
        if ended.state == TeamJobState::Done && ended.note.is_none() {
            ended.note = Some(Note::ErrorAfterReport {
                reason: super::cause::reason(&error).unwrap_or_default(),
            });
        }
    }
    if let Some(Vanished::Quiet { minutes, step }) = vanished
        && ended.state == TeamJobState::Failed
        && has_session
    {
        // Hung, not failed: it goes on in its conversation, checking where things stand.
        ended.state = TeamJobState::Paused;
        ended.note = Some(Note::Unresponsive {
            helper: task.helper_name.clone(),
            minutes,
            step,
        });
    }
    ended
}

/// Ends a program that stopped answering: its whole group, killed if it does not go.
fn end_unanswering(process: &Process, escalate_at: &mut Option<Instant>) {
    let _ = process.input.try_send(SessionInput::Signal(Signal::Term));
    let at = Instant::now() + TERMINATE_GRACE;
    *escalate_at = Some(escalate_at.map_or(at, |earlier| earlier.min(at)));
}

/// Records what the output said, in order, with Claude Code taking the messages written to it.
async fn transcribe(team: &Team, id: &str, reader: &mut Parser, input: &mut Input) {
    let mut items = Vec::new();
    // The latest to-do list it wrote (a task of a team keeps it in its pack).
    let mut todos = None;
    for piece in reader.take_pieces() {
        match piece {
            Piece::Item(item) => {
                todos = crate::team::roles::pack::todos_of_item(&item).or(todos);
                items.push(item);
            }
            Piece::Took(words) => {
                team.record(id, std::mem::take(&mut items));
                input.took(team, id, &words);
            }
        }
    }
    if team.record(id, items) {
        team.flush_live(id).await;
    }
    if let Some(todos) = todos {
        team.handoff_derived(id, &todos).await;
    }
}

fn stderr_item(line: &[u8]) -> TeamJobItem {
    TeamJobItem::Output {
        stream: TeamOutputStream::Stderr,
        text: bound::output(&String::from_utf8_lossy(line), bound::MAX_LINE),
    }
}

fn on_wish(
    wished: Wish,
    seen: &mut Seen,
    reader: &Parser,
    process: &Process,
    escalate_at: &mut Option<Instant>,
) {
    match wished {
        Wish::Run => {}
        Wish::Pause => begin_pause(seen, reader, process, escalate_at),
        Wish::Cancel => stop(seen, Stop::Cancel, process, escalate_at),
        Wish::Shutdown => stop(seen, Stop::Shutdown, process, escalate_at),
    }
}

async fn until(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

async fn hear(team: &Team, id: &str, said: Said, seen: &mut Seen) {
    match said {
        Said::ToolsMissing { servers } => {
            if !seen.is_started && seen.tools_missing.is_none() {
                seen.tools_missing = Some(servers);
            }
        }
        Said::Started { .. } if seen.is_started => {}
        Said::Started { session, model } => {
            seen.is_started = true;
            seen.has_session = true;
            team.change(id, true, |entry| {
                entry.session = Some(session);
                if model.is_some() {
                    entry.job.model = model;
                }
            })
            .await;
        }
        Said::ToolUse { step, host_job } => {
            if let Some(job) = host_job
                && seen.host_jobs.len() < MAX_HOST_JOBS
            {
                seen.host_jobs.push(job);
            }
            team.step(id, step);
        }
        Said::Usage { kind, reading } => {
            let account = team.board().get(id).and_then(|entry| entry.job.helper);
            if let Some(account) = account {
                team.observe_quota(account, vec![(kind, reading)]).await;
            }
        }
        Said::Finished { text, is_error } => {
            if is_error && let Some(report) = seen.report.clone() {
                // A dropped stream or a network error after the report does not undo the work.
                seen.error_after_report = Some(text);
                seen.result = Some((report, false));
                return;
            }
            // Kept at once: a stop while the branch is read must not lose it. A helper that
            // read more messages ends more turns; the last one's words are the report.
            team.keep_report(id, &text).await;
            if !is_error && !text.trim().is_empty() {
                seen.report = Some(text.clone());
            }
            seen.result = Some((text, is_error));
        }
    }
}

/// Stops at the end of the step under way, or now when none is.
fn begin_pause(
    seen: &mut Seen,
    reader: &Parser,
    process: &Process,
    escalate_at: &mut Option<Instant>,
) {
    if seen.pause.is_some() || seen.stop.is_some() {
        return;
    }
    seen.pause = Some(Pause {
        force_at: Instant::now() + PAUSE_GRACE,
        forced: None,
        is_interrupted: false,
        was_reported: false,
    });
    // A run whose conversation has not started yet waits for it (at most until `force_at`).
    if !reader.is_mid_step() && seen.has_session {
        interrupt(seen, process, escalate_at, None);
    }
}

/// As Esc or Ctrl-C does: the helper stops the turn and, run this way, ends. An agent's
/// whole process group gets it.
fn interrupt(
    seen: &mut Seen,
    process: &Process,
    escalate_at: &mut Option<Instant>,
    forced: Option<String>,
) {
    let was_reported = seen.report.is_some();
    let Some(pause) = seen.pause.as_mut() else {
        return;
    };
    if pause.is_interrupted {
        return;
    }
    pause.is_interrupted = true;
    pause.was_reported = was_reported;
    pause.forced = forced;
    let _ = process.input.try_send(SessionInput::Signal(Signal::Int));
    escalate_at.get_or_insert(Instant::now() + INTERRUPT_GRACE);
}

fn stop(seen: &mut Seen, why: Stop, process: &Process, escalate_at: &mut Option<Instant>) {
    if seen.stop.is_some() {
        return;
    }
    seen.stop = Some(why);
    let (signal, grace) = match why {
        Stop::Shutdown => (Signal::Int, SHUTDOWN_GRACE),
        Stop::Cancel => (Signal::Term, TERMINATE_GRACE),
    };
    let _ = process.input.try_send(SessionInput::Signal(signal));
    let at = Instant::now() + grace;
    *escalate_at = Some(escalate_at.map_or(at, |earlier| earlier.min(at)));
}

/// The state a run reached, from what it saw; `complaint` is the last error an agent
/// reported in its own events.
fn decide(task: &Task, seen: Seen, complaint: Option<&str>) -> Ended {
    let Seen {
        result,
        has_session,
        stop,
        pause,
        host_jobs,
        is_account_stopped,
        exit,
        stderr,
        tools_missing,
        ..
    } = seen;
    if let (None, Some(servers)) = (stop, tools_missing) {
        return Ended::new(
            TeamJobState::Failed,
            Note::ToolsMissing {
                helper: task.helper_name.clone(),
                servers,
            },
        );
    }
    let stderr = String::from_utf8_lossy(&stderr);
    let unresumable = || Ended::new(TeamJobState::Failed, task.no_conversation());
    // Interrupted by a pause before it reported, a helper may still end with a line about why
    // it stopped, such as a sign-in or organization check that the interrupt cut short: the
    // pause decides, not that line.
    let is_pausing = pause
        .as_ref()
        .is_some_and(|pause| pause.is_interrupted && !pause.was_reported);
    let is_line = |text: &str| text.lines().count() <= 1 && text.chars().count() <= 300;
    match (stop, &result) {
        (Some(Stop::Cancel), _) => return Ended::cancelled(),
        (None, Some((text, false))) if is_pausing && is_line(text) => {}
        // A one-line "success" that is really a sign-in or limit message is a failure.
        (_, Some((text, false)))
            if text.lines().count() <= 1
                && text.chars().count() <= 300
                && task.cause_of_line(text).is_some() =>
        {
            return Ended::new(
                TeamJobState::Failed,
                task.cause_of_line(text)
                    .unwrap_or_else(|| task.no_conversation()),
            );
        }
        (_, Some((text, false))) => {
            return Ended {
                state: TeamJobState::Done,
                note: None,
                report: Some(text.clone()),
                outcome: None,
                pending: None,
            };
        }
        (Some(Stop::Shutdown), _) => {
            let (state, note) = super::lifecycle::interrupted(has_session);
            return Ended::new(state, note);
        }
        _ => {}
    }
    if let Some(pause) = pause.filter(|pause| pause.is_interrupted) {
        if !has_session {
            return unresumable();
        }
        return Ended::new(TeamJobState::Paused, pause_note(pause.forced, &host_jobs));
    }
    // A program read as plain text (a custom one or a catalog CLI) often says why it failed
    // on stderr only: with nothing on stdout, the note comes from stderr below.
    if let Some((text, true)) =
        result.filter(|(text, _)| !(task.can_rerun() && text.trim().is_empty()))
    {
        let note = task
            .cause(&text)
            .or_else(|| task.can_rerun().then(|| task.cause(&stderr)).flatten())
            .unwrap_or_else(|| task.reported_error(&text));
        return Ended {
            state: TeamJobState::Failed,
            note: Some(note),
            report: Some(text),
            outcome: None,
            pending: None,
        };
    }
    if is_account_stopped {
        return if has_session {
            Ended::new(
                TeamJobState::Paused,
                Note::HelperStopped {
                    helper: task.helper_name.clone(),
                },
            )
        } else {
            unresumable()
        };
    }
    let code = exit.map_or_else(
        || "unknown".to_owned(),
        |exit| exit.shell_code().to_string(),
    );
    let note = task
        .cause(&stderr)
        .or_else(|| complaint.and_then(|said| task.cause(said)))
        .unwrap_or_else(|| {
            let reason = complaint
                .and_then(cause::reason)
                .or_else(|| cause::reason(&stderr));
            task.no_report(code, reason)
        });
    Ended::new(TeamJobState::Failed, note)
}

fn pause_note(forced: Option<String>, host_jobs: &[(String, bool)]) -> Note {
    Note::Paused {
        step: forced,
        host_jobs: host_jobs
            .iter()
            .filter(|(_, is_detached)| !is_detached)
            .map(|(command, _)| command.clone())
            .collect(),
    }
}

#[cfg(test)]
#[path = "supervise_tests.rs"]
mod tests;
