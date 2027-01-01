//! Who asks the crew for something: the person, in the app, on a phone or with `cm`, or a plugin
//! by its own calls (`docs/plugins.md`〈協作裡的插件〉). It is said once, where a request comes in
//! (`dispatch`, the plugins' host, a phone's requests); what reaches the crew without it is
//! refused, never taken as the person's.

use std::future::Future;
use std::sync::Arc;

use cm_proto::{ApiError, PluginActor};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Asker {
    Person,
    Plugin(Arc<PluginActor>),
}

tokio::task_local! {
    static ASKER: Asker;
    static IN_WINDOW: ();
}

/// Runs `work` as asked by `asker`; what it starts in tasks of its own is not.
pub(crate) async fn asking<F: Future>(asker: Asker, work: F) -> F::Output {
    ASKER.scope(asker, work).await
}

/// Runs `work` as asked by the person in the App's own window, one that knows of every agent and
/// so says of each what there is to know before a press.
pub(crate) async fn asking_in_window<F: Future>(work: F) -> F::Output {
    IN_WINDOW.scope((), asking(Asker::Person, work)).await
}

/// Whether what is under way was asked for there, and not on a phone, with `cm` or in the window
/// of an older version.
pub(crate) fn is_in_window() -> bool {
    IN_WINDOW.try_with(|()| ()).is_ok()
}

/// Who asks for what is under way.
pub(crate) fn asker() -> Result<Asker, ApiError> {
    ASKER.try_with(Asker::clone).map_err(|_| {
        ApiError::internal("Claude Manager could not tell who asked for this; nothing was done")
    })
}

/// The person only: a plugin may never do this, whatever it is granted.
pub(crate) fn only_the_person(what: &str) -> Result<(), ApiError> {
    match asker()? {
        Asker::Person => Ok(()),
        Asker::Plugin(_) => Err(only_the_persons(what)),
    }
}

/// A plugin asked for what only the person may do.
pub(crate) fn only_the_persons(what: &str) -> ApiError {
    ApiError::invalid_request(format!("only the person {what}"))
        .with_param("reason", "only_the_person")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tidy() -> Arc<PluginActor> {
        Arc::new(PluginActor {
            id: "p1".into(),
            slug: "tidy".into(),
            name: "Tidy".into(),
        })
    }

    #[tokio::test]
    async fn nobody_said_is_refused_not_the_person() {
        let error = asker().unwrap_err();
        assert_eq!(error.code, cm_proto::ErrorCode::Internal);
        assert!(only_the_person("does this").is_err());
        let spawned = asking(Asker::Person, async {
            tokio::spawn(async { asker() }).await.unwrap()
        })
        .await;
        assert!(spawned.is_err(), "a task of its own does not carry it");
    }

    #[tokio::test]
    async fn a_press_in_the_window_is_the_persons_and_told_from_the_others() {
        let asked = asking_in_window(async { (asker().unwrap(), is_in_window()) });
        assert_eq!(asked.await, (Asker::Person, true));
        for asker in [Asker::Person, Asker::Plugin(tidy())] {
            assert!(!asking(asker, async { is_in_window() }).await);
        }
    }

    #[tokio::test]
    async fn the_asker_is_whom_the_request_came_from() {
        assert_eq!(
            asking(Asker::Person, async { asker() }).await.unwrap(),
            Asker::Person
        );
        let plugin = asking(Asker::Plugin(tidy()), async { asker() })
            .await
            .unwrap();
        assert_eq!(plugin, Asker::Plugin(tidy()));
        let refused = asking(Asker::Plugin(tidy()), async {
            only_the_person("lands a goal")
        })
        .await
        .unwrap_err();
        assert_eq!(refused.param("reason"), Some("only_the_person"));
        asking(Asker::Person, async { only_the_person("lands a goal") })
            .await
            .unwrap();
    }
}
