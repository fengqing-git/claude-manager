//! A page the person opened while the account's Google Chrome was open elsewhere: it waits for
//! their answer, and opens once Chrome opens here instead, if that takes no longer than
//! [`KEEP_FOR`] after they confirmed. Only the latest of an account waits; leaving Chrome where
//! it is, or opening it without a page, forgets it.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use serde_json::Value;
use tokio::time::Instant;

/// How long after the person confirmed the page still opens: taking Chrome over takes up to
/// `TAKE_OVER_LIMIT`.
const KEEP_FOR: Duration = Duration::from_secs(120);

#[derive(Default)]
pub(crate) struct PendingPages {
    pages: Mutex<HashMap<InstanceId, Page>>,
}

/// The request that opens it again: `browser.open` or `engine.openPage`, as it came.
struct Page {
    method: &'static str,
    params: Value,
}

impl PendingPages {
    pub(crate) fn keep(&self, instance: InstanceId, method: &'static str, params: Value) {
        self.lock().insert(instance, Page { method, params });
    }

    pub(crate) fn forget(&self, instance: InstanceId) {
        self.lock().remove(&instance);
    }

    /// The account's page, unless Chrome took too long to open here since the person
    /// `confirmed`.
    pub(crate) fn take(
        &self,
        instance: InstanceId,
        confirmed: Instant,
    ) -> Option<(&'static str, Value)> {
        let page = self.lock().remove(&instance)?;
        (confirmed.elapsed() < KEEP_FOR).then_some((page.method, page.params))
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Page>> {
        self.pages.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn keeps_the_latest_page_of_each_account_until_the_person_answers() {
        let pages = PendingPages::default();
        let (one, other) = (InstanceId::generate(), InstanceId::generate());
        pages.keep(
            one,
            "browser.open",
            json!({"instance": "a", "url": "https://a.test/"}),
        );
        pages.keep(one, "engine.openPage", json!({"id": "x"}));
        pages.keep(
            other,
            "browser.open",
            json!({"instance": "b", "url": "https://b.test/"}),
        );
        // However long the person takes to answer.
        tokio::time::advance(KEEP_FOR * 3).await;
        assert_eq!(
            pages.take(one, Instant::now()),
            Some(("engine.openPage", json!({"id": "x"}))),
            "the latest"
        );
        assert_eq!(pages.take(one, Instant::now()), None, "opened once");

        let confirmed = Instant::now();
        tokio::time::advance(KEEP_FOR - Duration::from_secs(1)).await;
        let page = pages.take(other, confirmed).map(|(method, _)| method);
        assert_eq!(page, Some("browser.open"), "Chrome took long to open here");
    }

    #[tokio::test(start_paused = true)]
    async fn drops_a_page_chrome_took_too_long_to_open_for() {
        let pages = PendingPages::default();
        let instance = InstanceId::generate();
        pages.keep(instance, "browser.open", json!({"url": "https://a.test/"}));
        let confirmed = Instant::now();
        tokio::time::advance(KEEP_FOR).await;
        assert_eq!(pages.take(instance, confirmed), None);
        assert_eq!(pages.take(instance, Instant::now()), None, "and forgets it");
    }

    #[tokio::test]
    async fn forgets_a_page_when_chrome_is_left_there_or_opened_without_one() {
        let pages = PendingPages::default();
        let instance = InstanceId::generate();
        pages.keep(instance, "browser.open", json!({"url": "https://a.test/"}));
        pages.forget(instance);
        assert_eq!(pages.take(instance, Instant::now()), None);
    }
}
