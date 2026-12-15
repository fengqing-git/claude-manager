//! Pages for an account's Google Chrome in Linux that the person opens from this app
//! (`browser.open`, `engine.openPage`, a link in Claude Desktop). The daemon shows a page in
//! whichever app shows the account's Chrome, on another computer too, and another computer's
//! daemon has its own computer's app open Chrome for it. So the account's Chrome opens here
//! first, wherever the daemon runs on another computer or the accounts' browser is Chrome in
//! Linux; a page then goes to it. Chrome open in another app is the person's to move here
//! (`elsewhere`): the page waits for their answer.

use cm_model::{DesktopApp, InstanceId};
use cm_proto::method::{self, Call, Method, SystemSnapshot};
use cm_proto::{ApiError, ErrorCode};
use serde_json::Value;
use tauri::{AppHandle, Manager};

use super::elsewhere::{self, PendingPages};
use super::guest::GuestBrowser;
use super::status::AppKey;
use crate::link::DaemonLink;

/// The request, when it is a page for an account's Chrome.
pub(crate) fn page_method(method: &str) -> Option<&'static str> {
    [method::BrowserOpen::NAME, method::EngineOpenPage::NAME]
        .into_iter()
        .find(|page| *page == method)
}

/// Sends the page request `method` on, once the account's Chrome is open here where it should
/// be: then a page without an address answers with the browser's status alone, as the daemon
/// does for one it shows. `busy` with `reason: open_elsewhere` while Chrome is open in another
/// app.
pub(crate) async fn open(
    handle: &AppHandle,
    link: &DaemonLink,
    method: &'static str,
    params: Value,
) -> Result<Value, ApiError> {
    let page = if opens_here(handle, link) {
        page_of(link, method, &params).await
    } else {
        None
    };
    let Some(page) = page else {
        return link.call(method, params).await;
    };
    let pages = handle.state::<PendingPages>();
    if !page.has_address {
        // Chrome alone: a page that waited for it is not wanted any more.
        pages.forget(page.instance);
    }
    let key = AppKey::new(page.instance, DesktopApp::Chrome);
    match elsewhere::open_where_admitted(handle, link, key).await {
        Ok(()) => {}
        // The accounts' browser is not Chrome in Linux: the daemon shows the page as it does.
        Err(error) if error.code == ErrorCode::InvalidRequest => {
            return link.call(method, params).await;
        }
        Err(error) => {
            if elsewhere::is_marked(&error) && page.has_address {
                pages.keep(page.instance, method, params);
            }
            return Err(error);
        }
    }
    if page.has_address || !link.is_remote() {
        link.call(method, params).await
    } else {
        // Another computer's daemon would have that computer's app show Chrome as well.
        let target = serde_json::json!({ "instance": page.instance });
        link.call(method::BrowserStatusGet::NAME, target).await
    }
}

/// Only Claude Manager knows where the accounts' browser is (a desktop helper does not), and
/// only it opens Chrome first: for a daemon on another computer always, as one on this computer
/// lets every app show Chrome.
fn opens_here(handle: &AppHandle, link: &DaemonLink) -> bool {
    handle
        .try_state::<GuestBrowser>()
        .is_some_and(|guest| link.is_remote() || guest.is_active() == Some(true))
}

struct Page {
    instance: InstanceId,
    has_address: bool,
}

/// The account a page is for. A request nobody could read, or a sign-in the daemon does not
/// know, goes on as it is, for the daemon to answer.
async fn page_of(link: &DaemonLink, method: &str, params: &Value) -> Option<Page> {
    match Call::decode(method, params.clone()).ok()? {
        Call::BrowserOpen(open) => Some(Page {
            instance: open.instance,
            has_address: open.url.is_some(),
        }),
        Call::EngineOpenPage(target) => {
            let snapshot = link.call_typed::<SystemSnapshot>(()).await.ok()?;
            let signing_in = snapshot
                .authorizations
                .iter()
                .find(|authorization| authorization.id == target.id)?;
            Some(Page {
                instance: signing_in.instance,
                has_address: true,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_requests_that_open_a_page() {
        assert_eq!(page_method("browser.open"), Some("browser.open"));
        assert_eq!(page_method("engine.openPage"), Some("engine.openPage"));
        assert_eq!(page_method("browser.close"), None);
        assert_eq!(page_method("desktop.open"), None);
    }
}
