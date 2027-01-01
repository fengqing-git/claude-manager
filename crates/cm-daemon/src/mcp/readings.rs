//! Readings of what Claude Code on this computer is configured with (`discovery`), one at a time.
//! Each connection asks what is configured now, and all of an account's conversations may come
//! back at once: those who asked before a reading began share it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cm_proto::ApiError;

use super::catalog::is_within;
use super::discovery::{Discovered, Discovery};
use crate::errors::api;

/// How long one decision waits for the configuration files; the read itself carries on.
const LIMIT: Duration = Duration::from_secs(8);

/// What a reading goes by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Sources {
    pub(super) claude_json: PathBuf,
    /// The folders some account can work in.
    pub(super) shared: Vec<PathBuf>,
    /// Those of them some account can write to.
    pub(super) writable: Vec<PathBuf>,
}

#[derive(Debug, Default)]
pub(super) struct Readings {
    /// Held by the one that runs, and waited for without a blocking thread.
    turn: Arc<tokio::sync::Mutex<Turn>>,
    /// How many began.
    begun: AtomicU64,
}

#[derive(Debug, Default)]
struct Turn {
    discovery: Discovery,
    last: Option<Reading>,
}

#[derive(Debug)]
struct Reading {
    /// Which it was of those that began.
    number: u64,
    sources: Sources,
    found: Vec<Discovered>,
}

impl Readings {
    /// Every server configured in Claude Code, as its files are at this moment or a later one.
    pub(super) async fn read(&self, sources: Sources) -> Result<Vec<Discovered>, ApiError> {
        let earlier = self.begun.load(Ordering::SeqCst);
        // A read stuck in the file system keeps its turn until it returns; later decisions
        // give up waiting instead of each parking another blocking thread behind it.
        let deadline = tokio::time::Instant::now() + LIMIT;
        let turn = Arc::clone(&self.turn).lock_owned();
        let mut turn = tokio::time::timeout_at(deadline, turn)
            .await
            .map_err(|_| late())?;
        if let Some(last) = &turn.last
            && last.number > earlier
            && last.sources == sources
        {
            return Ok(last.found.clone());
        }
        let number = self.begun.fetch_add(1, Ordering::SeqCst) + 1;
        let reading = tokio::task::spawn_blocking(move || {
            let Sources {
                claude_json,
                shared,
                writable,
            } = &sources;
            let found = turn.discovery.read(
                claude_json,
                shared,
                |project| {
                    shared
                        .iter()
                        .any(|folder| is_within(folder, project) || is_within(project, folder))
                },
                |file| writable.iter().any(|folder| is_within(file, folder)),
            );
            turn.last = Some(Reading {
                number,
                sources,
                found: found.clone(),
            });
            found
        });
        tokio::time::timeout_at(deadline, reading)
            .await
            .map_err(|_| late())?
            .map_err(api)
    }
}

fn late() -> ApiError {
    tracing::warn!("reading the MCP configuration files took too long");
    ApiError::new(
        cm_proto::ErrorCode::Busy,
        "the MCP configuration files could not be read in time",
    )
}

#[cfg(test)]
mod tests {
    use std::pin::pin;

    use futures::poll;
    use serde_json::json;

    use super::*;

    struct Files(tempfile::TempDir);

    impl Files {
        fn with(server: &str) -> Self {
            let files = Self(tempfile::tempdir().unwrap());
            files.write(server);
            files
        }

        fn write(&self, server: &str) {
            let config = json!({"mcpServers": {server: {"command": "true"}}});
            std::fs::write(self.sources().claude_json, config.to_string()).unwrap();
        }

        fn sources(&self) -> Sources {
            Sources {
                claude_json: self.0.path().join(".claude.json"),
                shared: Vec::new(),
                writable: Vec::new(),
            }
        }

        /// A folder in it that is shared and has a server of its own.
        fn project(&self) -> PathBuf {
            let folder = self.0.path().join("project");
            std::fs::create_dir(&folder).unwrap();
            let config = json!({"mcpServers": {"of the project": {"command": "true"}}});
            std::fs::write(folder.join(".mcp.json"), config.to_string()).unwrap();
            folder
        }
    }

    fn names(found: Result<Vec<Discovered>, ApiError>) -> Vec<String> {
        found.unwrap().into_iter().map(|found| found.name).collect()
    }

    fn begun(readings: &Readings) -> u64 {
        readings.begun.load(Ordering::SeqCst)
    }

    #[tokio::test]
    async fn all_who_wait_for_a_reading_share_it() {
        let readings = Readings::default();
        let files = Files::with("before");
        let running = Arc::clone(&readings.turn).lock_owned().await;
        let crowd = (0..400).map(|_| readings.read(files.sources()));
        let mut crowd = pin!(futures::future::join_all(crowd));
        assert!(poll!(&mut crowd).is_pending());
        files.write("changed meanwhile");
        drop(running);
        for found in crowd.await {
            assert_eq!(names(found), ["changed meanwhile"]);
        }
        assert_eq!(begun(&readings), 1);
    }

    #[tokio::test]
    async fn whoever_asks_after_a_reading_began_waits_for_the_next() {
        let readings = Readings::default();
        let files = Files::with("before");
        assert_eq!(names(readings.read(files.sources()).await), ["before"]);
        files.write("since then");
        assert_eq!(names(readings.read(files.sources()).await), ["since then"]);
        assert_eq!(begun(&readings), 2);

        // This one has read the files and not said so yet.
        let mut running = Arc::clone(&readings.turn).lock_owned().await;
        let number = readings.begun.fetch_add(1, Ordering::SeqCst) + 1;
        files.write("later still");
        let mut asked = pin!(readings.read(files.sources()));
        assert!(poll!(&mut asked).is_pending());
        running.last.as_mut().unwrap().number = number;
        drop(running);
        assert_eq!(names(asked.await), ["later still"]);
        assert_eq!(begun(&readings), 4);
    }

    #[tokio::test]
    async fn a_reading_of_other_files_is_not_shared() {
        let readings = Readings::default();
        let [one, other] = ["one", "other"].map(Files::with);
        let mut shared = one.sources();
        shared.shared.push(one.project());
        let running = Arc::clone(&readings.turn).lock_owned().await;
        let asked = [one.sources(), other.sources(), shared].map(|it| readings.read(it));
        let mut asked = pin!(futures::future::join_all(asked));
        assert!(poll!(&mut asked).is_pending());
        drop(running);
        let found: Vec<_> = asked.await.into_iter().map(names).collect();
        let expected: [&[&str]; 3] = [&["one"], &["other"], &["one", "of the project"]];
        assert_eq!(found, expected);
        assert_eq!(begun(&readings), 3);
    }

    /// Whoever waits behind it gives up, and has begun nothing.
    #[tokio::test(start_paused = true)]
    async fn a_reading_that_is_stuck_is_not_waited_for_without_end() {
        let readings = Readings::default();
        let files = Files::with("never read");
        let _stuck = Arc::clone(&readings.turn).lock_owned().await;
        let started = tokio::time::Instant::now();
        let crowd = (0..400).map(|_| readings.read(files.sources()));
        for refused in futures::future::join_all(crowd).await {
            assert_eq!(refused.unwrap_err().code, cm_proto::ErrorCode::Busy);
        }
        assert_eq!(started.elapsed().as_secs(), LIMIT.as_secs());
        assert_eq!(begun(&readings), 0);
    }
}
