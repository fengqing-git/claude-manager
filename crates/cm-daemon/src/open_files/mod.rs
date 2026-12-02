//! The files the whole Mac has open at once (`docs/delegation.md`〈這台 Mac 開啟的檔案〉): when
//! every program together reaches `kern.maxfiles`, none can open another file and macOS stalls.
//! Read once a minute ([`level`] decides what a reading calls for): from 70 % the log names this
//! user's programs holding the most; from 85 % agents on this Mac start no new runs until it
//! falls under 80 % (accounts' Linux has limits of its own and goes on), and the app tells the
//! person once per peak (`notice` `open_files_low`). Bug reports carry the recent readings
//! ([`history`]). Windows has no such machine-wide limit, so nothing runs there.

mod history;
mod level;
pub(crate) mod source;

use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_proto::{Event, Notice, NoticeCode};
use jiff::Timestamp;
use serde_json::Value;
use tokio::time::{Instant, MissedTickBehavior};

use self::history::History;
pub(crate) use self::level::RELEASE_PERCENT;
use self::level::{Step, WARN_PERCENT, Watch};
use self::source::{Holder, Reading, Source, ThisMac};
use crate::daemon::Daemon;
use crate::errors::Chain;

const PERIOD: Duration = Duration::from_secs(60);
/// Programs the log and the report name.
const TOP: usize = 5;
/// Programs the notification names.
const NAMED: usize = 3;

pub(crate) struct OpenFiles {
    source: Mutex<Arc<dyn Source>>,
    state: Mutex<State>,
    /// One reading at a time: the minute's, a report's, or one a test asks for.
    reading: tokio::sync::Mutex<()>,
}

#[derive(Default)]
struct State {
    watch: Watch,
    history: History,
    /// The last reading failed; the next failure is not logged again.
    is_failing: bool,
}

impl OpenFiles {
    pub(crate) fn new() -> Self {
        Self {
            source: Mutex::new(Arc::new(ThisMac)),
            state: Mutex::default(),
            reading: tokio::sync::Mutex::new(()),
        }
    }

    /// Reads from `source` from now on. Tests of the fake build.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn replace_source(&self, source: Arc<dyn Source>) {
        *self.source.lock().unwrap_or_else(PoisonError::into_inner) = source;
    }

    fn source(&self) -> Arc<dyn Source> {
        Arc::clone(&self.source.lock().unwrap_or_else(PoisonError::into_inner))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Every change leaves the state whole, even if a holder panicked.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `system-files.json`: `None` where nothing can be read (Windows).
    pub(crate) async fn report(&self) -> Option<Value> {
        let _one = self.reading.lock().await;
        let source = self.source();
        let now = tokio::task::spawn_blocking(move || {
            let reading = source.read()?;
            let holders = source.holders(TOP).unwrap_or_default();
            Ok::<_, io::Error>((Timestamp::now(), reading, holders))
        })
        .await
        .ok()
        .and_then(Result::ok);
        let state = self.state();
        if now.is_none() && state.history.is_empty() {
            return None;
        }
        Some(state.history.report(now, state.watch.is_holding()))
    }
}

/// Reads once a minute until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    if cfg!(windows) {
        return;
    }
    let weak = Arc::downgrade(daemon);
    let shutdown = daemon.shutdown.clone();
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(PERIOD);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                () = shutdown.cancelled() => return,
                _ = ticks.tick() => {}
            }
            let Some(daemon) = weak.upgrade() else {
                return;
            };
            read(&daemon).await;
        }
    });
}

/// One reading, and what it calls for.
pub(crate) async fn read(daemon: &Daemon) {
    let files = &daemon.open_files;
    let _one = files.reading.lock().await;
    let source = files.source();
    let reading = {
        let source = Arc::clone(&source);
        tokio::task::spawn_blocking(move || source.read()).await
    };
    let reading = match reading {
        Ok(Ok(reading)) => reading,
        Ok(Err(error)) => {
            let mut state = files.state();
            if !std::mem::replace(&mut state.is_failing, true) {
                tracing::warn!(error = %Chain(&error), "could not read how many files this Mac has open");
            }
            return;
        }
        Err(_) => return,
    };
    let (step, wants_holders) = {
        let mut state = files.state();
        state.is_failing = false;
        let step = state.watch.observe(reading, Instant::now());
        let is_fullest = reading.reaches(WARN_PERCENT) && state.history.is_new_peak(reading);
        (step, step.log || step.notify || is_fullest)
    };
    let holders = if wants_holders {
        match tokio::task::spawn_blocking(move || source.holders(TOP)).await {
            Ok(Ok(holders)) => Some(holders),
            Ok(Err(error)) => {
                tracing::debug!(error = %Chain(&error), "could not tell which programs hold the most files");
                Some(Vec::new())
            }
            Err(_) => None,
        }
    } else {
        None
    };
    files
        .state()
        .history
        .record(Timestamp::now(), reading, holders.as_deref());
    act(
        daemon,
        reading,
        step,
        holders.as_deref().unwrap_or_default(),
    );
}

fn act(daemon: &Daemon, reading: Reading, step: Step, holders: &[Holder]) {
    let (percent, open, limit) = (reading.percent(), reading.open, reading.limit);
    if step.log {
        tracing::warn!(
            percent,
            open,
            limit,
            programs = %source::listed(holders),
            "this Mac has most of the files it can have open at once in use"
        );
    }
    match step.hold {
        Some(true) => {
            tracing::warn!(
                percent,
                resume_below = RELEASE_PERCENT,
                "agents on this Mac start no new runs until fewer files are open"
            );
            daemon.crew.hold_agents(true);
        }
        Some(false) => {
            tracing::info!(percent, "agents on this Mac may start runs again");
            daemon.crew.hold_agents(false);
        }
        None => {}
    }
    if step.calmed {
        tracing::info!(
            percent,
            open,
            limit,
            "this Mac's open files are back to normal"
        );
    }
    if step.notify {
        daemon
            .events
            .publish(Event::Notice(notice(reading, holders)));
    }
}

fn notice(reading: Reading, holders: &[Holder]) -> Notice {
    let params = BTreeMap::from([
        ("percent".to_owned(), reading.percent().to_string()),
        ("open".to_owned(), reading.open.to_string()),
        ("limit".to_owned(), reading.limit.to_string()),
        ("resumeBelow".to_owned(), RELEASE_PERCENT.to_string()),
        (
            "programs".to_owned(),
            source::names(holders, NAMED).join("\n"),
        ),
    ]);
    Notice {
        code: NoticeCode::OpenFilesLow,
        instance: None,
        params,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_says_how_full_and_who_holds_the_most() {
        let holders = [
            Holder {
                name: "codex".into(),
                pid: 812,
                open: 2400,
            },
            Holder {
                name: "codex".into(),
                pid: 813,
                open: 2300,
            },
            Holder {
                name: "node".into(),
                pid: 90,
                open: 1300,
            },
            Holder {
                name: "Google Chrome".into(),
                pid: 77,
                open: 900,
            },
            Holder {
                name: "zsh".into(),
                pid: 5,
                open: 30,
            },
        ];
        let notice = notice(
            Reading {
                open: 106_903,
                limit: 122_880,
            },
            &holders,
        );
        assert_eq!(notice.code, NoticeCode::OpenFilesLow);
        assert_eq!(notice.instance, None);
        let params: Vec<(&str, &str)> = notice
            .params
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        assert_eq!(
            params,
            [
                ("limit", "122880"),
                ("open", "106903"),
                ("percent", "86"),
                ("programs", "codex\nnode\nGoogle Chrome"),
                ("resumeBelow", "80"),
            ]
        );
    }
}
