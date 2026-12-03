use std::sync::Arc;

use cm_proto::{
    ApiError, BrowserLocalService, BrowserLocalServicesQuery, RemoveBrowserLocalService,
    SetBrowserLocalService,
};
use cm_store::BrowserLocalServiceRecord;

use crate::daemon::Daemon;
use crate::resolve;

pub(crate) async fn list(
    daemon: &Arc<Daemon>,
    params: BrowserLocalServicesQuery,
) -> Result<Vec<BrowserLocalService>, ApiError> {
    in_use(daemon)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    Ok(daemon
        .local_services
        .list(instance.id)
        .await?
        .into_iter()
        .map(view)
        .collect())
}

pub(crate) async fn set(
    daemon: &Arc<Daemon>,
    params: SetBrowserLocalService,
) -> Result<BrowserLocalService, ApiError> {
    in_use(daemon)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let update_lock = daemon.instance_update_lock(instance.id);
    let _update = update_lock.lock().await;
    let record = BrowserLocalServiceRecord {
        instance: instance.id,
        target: params.target,
        port: params.port,
        enabled: params.enabled,
    };
    daemon.local_services.set(record.clone()).await?;
    Ok(view(record))
}

pub(crate) async fn remove(
    daemon: &Arc<Daemon>,
    params: RemoveBrowserLocalService,
) -> Result<(), ApiError> {
    in_use(daemon)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let update_lock = daemon.instance_update_lock(instance.id);
    let _update = update_lock.lock().await;
    daemon
        .local_services
        .remove(instance.id, params.target, params.port)
        .await
}

/// These rules open this computer's account browser to local sites. The browser in an account's
/// Linux does not use them; the ones set before are kept as they are.
fn in_use(daemon: &Daemon) -> Result<(), ApiError> {
    if crate::browser::is_off(daemon) {
        return Err(ApiError::invalid_request(
            "this account's browser is Google Chrome in its Linux, which has no local services",
        ));
    }
    Ok(())
}

fn view(record: BrowserLocalServiceRecord) -> BrowserLocalService {
    BrowserLocalService {
        instance_id: record.instance,
        target: record.target,
        port: record.port,
        enabled: record.enabled,
        url: format!("http://{}:{}", record.target.hostname(), record.port),
    }
}
