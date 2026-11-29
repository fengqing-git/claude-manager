use std::future::Future;
use std::io;
use std::time::Duration;

use serde::Serialize;
use serde_json::json;

use super::cleanup::{Step, protected};
use super::{Config, Fixture, Result};
use crate::mcp::FixtureMcp;

#[derive(Serialize)]
pub(super) struct CloseReport {
    pub(super) node_eof: Option<Step>,
    pub(super) core_closed: Step,
}

impl CloseReport {
    pub(super) fn result(&self) -> Result<()> {
        let failures = self
            .node_eof
            .iter()
            .chain(std::iter::once(&self.core_closed))
            .filter_map(|step| step.failure.as_deref())
            .collect::<Vec<_>>();
        if self.core_closed.attempted
            && self.core_closed.passed
            && self
                .node_eof
                .as_ref()
                .is_none_or(|step| step.attempted && step.passed)
        {
            Ok(())
        } else {
            Err(io::Error::other(if failures.is_empty() {
                "fixture Node or browser shutdown was not verified".to_owned()
            } else {
                failures.join("; ")
            })
            .into())
        }
    }
}

pub(super) async fn close(client: &mut Option<FixtureMcp>, browser: &mut Fixture) -> CloseReport {
    collect(
        client
            .take()
            .map(|client| async { client.eof().await.map_err(Into::into) }),
        browser.close(),
    )
    .await
}

async fn collect(
    node: Option<impl Future<Output = Result<()>>>,
    browser: impl Future<Output = Result<()>>,
) -> CloseReport {
    let node_eof = match node {
        Some(node) => Some(Step::from_result(
            &protected("fixture Node EOF", Some(Duration::from_secs(20)), node).await,
        )),
        None => None,
    };
    let core_closed = Step::from_result(
        &protected(
            "fixture browser close",
            Some(Duration::from_secs(60)),
            browser,
        )
        .await,
    );
    CloseReport {
        node_eof,
        core_closed,
    }
}

pub(super) async fn failed_launch<T>(
    config: &Config,
    label: &str,
    failure: Box<dyn std::error::Error + Send + Sync>,
    client: &mut Option<FixtureMcp>,
    browser: &mut Fixture,
) -> Result<T> {
    let closed = close(client, browser).await;
    let cleanup = closed.result();
    let saved = config.write_json(
        &format!("{label}-launch-failure.json"),
        &json!({"v":1,"passed":false,"failure":failure.to_string(),"cleanup":closed}),
    );
    let mut failures = vec![failure.to_string()];
    if let Err(error) = cleanup {
        failures.push(error.to_string());
    }
    if let Err(error) = saved {
        failures.push(format!("saving participant launch cleanup failed: {error}"));
    }
    Err(io::Error::other(failures.join("; ")).into())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_missing_shutdown_result_is_not_accepted_as_success() {
        let closed = CloseReport {
            node_eof: Some(Step::default()),
            core_closed: Step::from_result(&Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())),
        };
        assert!(closed.result().is_err());
    }

    #[tokio::test]
    async fn node_and_browser_close_errors_are_both_retained() {
        let core_attempted = Cell::new(false);
        let closed = collect(
            Some(async { Err(io::Error::other("injected Node EOF failure").into()) }),
            async {
                core_attempted.set(true);
                Err(io::Error::other("injected core close failure").into())
            },
        )
        .await;
        assert!(core_attempted.get());
        assert!(!closed.node_eof.as_ref().unwrap().passed);
        assert!(!closed.core_closed.passed);
        let failure = closed.result().unwrap_err().to_string();
        assert!(failure.contains("Node EOF failure"));
        assert!(failure.contains("core close failure"));
        let saved = serde_json::to_value(&closed).unwrap();
        assert_eq!(saved["core_closed"]["attempted"], true);
    }

    #[tokio::test]
    async fn node_panic_still_closes_the_browser_and_is_not_counted_as_eof() {
        let core_attempted = Cell::new(false);
        let closed = collect(
            Some(async { panic!("injected Node cleanup panic") }),
            async {
                core_attempted.set(true);
                Ok(())
            },
        )
        .await;
        assert!(core_attempted.get());
        assert!(closed.core_closed.passed);
        assert!(!closed.node_eof.as_ref().unwrap().passed);
        assert!(
            closed
                .result()
                .unwrap_err()
                .to_string()
                .contains("panicked")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn node_eof_timeout_still_closes_the_browser_and_preserves_failure() {
        let closed = collect(Some(std::future::pending()), async { Ok(()) }).await;
        assert!(!closed.node_eof.as_ref().unwrap().passed);
        assert!(closed.core_closed.passed);
        assert!(closed.result().unwrap_err().to_string().contains("elapsed"));
    }
}
