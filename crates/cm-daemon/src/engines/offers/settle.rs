//! Asking about a sign-in once what is known of the account has caught up with it.

use std::sync::{Arc, Weak};
use std::time::Duration;

use cm_instance::EnginePlace;
use cm_model::InstanceId;
use cm_proto::EngineOffer;

use super::account::{Account, Whom, askable};
use crate::daemon::Daemon;

/// How long after a sign-in it is asked about: what is read of the account has settled then.
const SETTLE: Duration = Duration::from_secs(2);
/// How many times it is looked at, that long apart, before there is nothing to ask: some of what
/// is known of the account may still be about the sign-in before.
const LOOKS: u32 = 5;

/// Asks about the sign-in of `whom` once it settled.
pub(super) fn settle(
    daemon: &Arc<Daemon>,
    instance: InstanceId,
    account: &mut Account,
    whom: Whom,
) {
    let cancel = account.settle(whom.clone());
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        tokio::select! {
            () = cancel.cancelled() => {}
            () = ask(daemon, instance, whom) => {}
        }
    });
}

async fn ask(daemon: Weak<Daemon>, instance: InstanceId, whom: Whom) {
    let mut looks = 0;
    loop {
        tokio::time::sleep(SETTLE).await;
        let Some(daemon) = daemon.upgrade() else {
            return;
        };
        let authorizations = &daemon.authorizations;
        // Reading Linux takes a while: meanwhile one may start, or the account change.
        let is_allowed = !authorizations.is_under_way(instance)
            && askable_now(&daemon, instance, &whom).is_some()
            && !is_refused(&daemon, instance, whom.as_deref()).await;
        // Its end may leave nothing to ask.
        if authorizations.is_under_way(instance) {
            continue;
        }
        looks += 1;
        let offer = askable_now(&daemon, instance, &whom).filter(|_| is_allowed);
        let is_settled = offer.is_some() || looks == LOOKS;
        let offers = &daemon.engine_offers;
        let is_changed = offers.change(instance, |account| {
            if is_settled {
                account.settled(&whom, offer);
            } else {
                account.goes_on_settling(&whom);
            }
        });
        if is_changed {
            offers.keep(instance).await;
        }
        if is_settled {
            return;
        }
    }
}

/// What may be asked about the sign-in of `whom` as the account stands now.
pub(super) fn askable_now(
    daemon: &Daemon,
    instance: InstanceId,
    whom: &Whom,
) -> Option<EngineOffer> {
    let handle = daemon.instances.get(instance)?;
    let setting = handle.engine_setting();
    handle.with_status(|status| askable(instance, status, setting, whom))
}

/// Whether authorizing `email` is not for the person to decide or would be refused, where the
/// account's status alone does not tell.
async fn is_refused(daemon: &Daemon, instance: InstanceId, email: Option<&str>) -> bool {
    let is_managed = daemon
        .store
        .call(move |store| store.is_company_managed(instance))
        .await
        .unwrap_or(true);
    if is_managed
        || !daemon.monitoring.is_evaluated(instance)
        || email.is_some_and(|email| daemon.monitoring.is_seat(email))
    {
        return true;
    }
    let account = daemon
        .instances
        .get(instance)
        .and_then(|handle| handle.account().cloned());
    let Some(account) = account else {
        return false;
    };
    // A key or a token set for the whole Linux comes before any account.
    account
        .engine_signed_in(EnginePlace::Own)
        .await
        .is_ok_and(|found| found.has_key)
}
