//! What the main window hears about each account's desktop sessions (`desktop-status`), and
//! what tells them apart ([`AppKey`]).

use cm_model::{DesktopApp, InstanceId};
use cm_proto::{ApiError, BootPhase, DesktopInstallProgress};
use serde::{Deserialize, Serialize};

/// One desktop app of one account: a session, and on macOS a helper, of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct AppKey {
    pub(crate) instance: InstanceId,
    pub(crate) app: DesktopApp,
}

impl AppKey {
    pub(crate) fn new(instance: InstanceId, app: DesktopApp) -> Self {
        Self { instance, app }
    }

    pub(crate) fn claude(instance: InstanceId) -> Self {
        Self::new(instance, DesktopApp::Claude)
    }
}

/// What the app is called in messages and on this computer.
pub(crate) fn app_name(app: DesktopApp) -> &'static str {
    match app {
        DesktopApp::Claude => "Claude Desktop",
        DesktopApp::Chrome => "Google Chrome",
    }
}

/// An error about a session of `app`: the sessions' messages are written about Claude Desktop,
/// which a session of Google Chrome names instead.
pub(crate) fn about(app: DesktopApp, mut error: ApiError) -> ApiError {
    if !app.is_claude() {
        error.message = error
            .message
            .replace(app_name(DesktopApp::Claude), app_name(app));
    }
    error
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Phase {
    Starting,
    Installing,
    Opening,
    Running,
    Closed,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopStatus {
    pub(crate) instance: String,
    /// Which app: a helper from before there were two names none, and runs Claude Desktop.
    #[serde(default)]
    pub(crate) app: DesktopApp,
    pub(crate) phase: Phase,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) boot_phase: Option<BootPhase>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) received: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) error: Option<ApiError>,
}

impl DesktopStatus {
    pub(crate) fn new(key: AppKey, phase: Phase) -> Self {
        Self {
            instance: key.instance.to_string(),
            app: key.app,
            phase,
            boot_phase: None,
            received: None,
            total: None,
            error: None,
        }
    }

    pub(crate) fn starting(key: AppKey, boot_phase: Option<BootPhase>) -> Self {
        Self {
            boot_phase,
            ..Self::new(key, Phase::Starting)
        }
    }

    pub(crate) fn installing(key: AppKey, progress: DesktopInstallProgress) -> Self {
        Self {
            received: Some(progress.received),
            total: progress.total,
            ..Self::new(key, Phase::Installing)
        }
    }

    pub(crate) fn failed(key: AppKey, error: ApiError) -> Self {
        Self {
            error: Some(about(key.app, error)),
            ..Self::new(key, Phase::Failed)
        }
    }

    /// The session it tells of; none for an account id nobody could have sent.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn key(&self) -> Option<AppKey> {
        let instance = self.instance.parse().ok()?;
        Some(AppKey::new(instance, self.app))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn leaves_out_what_a_phase_does_not_carry() {
        let instance = InstanceId::generate();
        let key = AppKey::claude(instance);
        assert_eq!(
            serde_json::to_value(DesktopStatus::new(key, Phase::Running)).unwrap(),
            json!({"instance": instance.to_string(), "app": "claude", "phase": "running"})
        );
        let starting = DesktopStatus::starting(key, Some(BootPhase::StartingLinux));
        assert_eq!(
            serde_json::to_value(starting).unwrap(),
            json!({"instance": instance.to_string(), "app": "claude", "phase": "starting", "bootPhase": "startingLinux"})
        );
        let installing = DesktopStatus::installing(
            key,
            DesktopInstallProgress {
                received: 10,
                total: None,
            },
        );
        assert_eq!(
            serde_json::to_value(installing).unwrap(),
            json!({"instance": instance.to_string(), "app": "claude", "phase": "installing", "received": 10})
        );
        let failed = DesktopStatus::failed(key, ApiError::disconnected());
        assert_eq!(
            serde_json::to_value(failed).unwrap()["error"]["code"],
            "disconnected"
        );
    }

    #[test]
    fn tells_the_apps_of_one_account_apart() {
        let instance = InstanceId::generate();
        let chrome = AppKey::new(instance, DesktopApp::Chrome);
        assert_ne!(chrome, AppKey::claude(instance));
        let status = DesktopStatus::new(chrome, Phase::Running);
        assert_eq!(serde_json::to_value(&status).unwrap()["app"], "chrome");
        assert_eq!(status.key(), Some(chrome));
        // A helper from before there were two apps names none.
        let old: DesktopStatus =
            serde_json::from_value(json!({"instance": instance, "phase": "running"})).unwrap();
        assert_eq!(old.key(), Some(AppKey::claude(instance)));
    }

    #[test]
    fn a_failure_names_the_app_it_is_about() {
        let instance = InstanceId::generate();
        let error = ApiError::internal("Claude Desktop's display in Linux stopped reading");
        let claude = DesktopStatus::failed(AppKey::claude(instance), error.clone());
        assert_eq!(claude.error, Some(error.clone()));
        let chrome = DesktopStatus::failed(AppKey::new(instance, DesktopApp::Chrome), error);
        assert_eq!(
            chrome.error.unwrap().message,
            "Google Chrome's display in Linux stopped reading"
        );
    }
}
