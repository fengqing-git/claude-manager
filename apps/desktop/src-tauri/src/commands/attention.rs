//! What the window wants the person to notice while they look elsewhere: how many tasks need
//! them (the Dock badge), and one that newly does, or a member that cannot work (one bounce of
//! the Dock icon). While the app has no Dock icon (`dock`), the menu bar extra carries the count
//! instead and the reminder becomes a system notification.

use cm_proto::ApiError;
use serde::Deserialize;
use tauri::{AppHandle, UserAttentionType};

#[cfg(target_os = "macos")]
use crate::native::NativeState;
#[cfg(target_os = "macos")]
use tauri::Manager;

use crate::{dock, native, window};

/// The badge reads the same to the person beyond this.
const MAX_BADGE: u32 = 9_999;
/// A task's or member's id, such as `t7k2a`.
const MAX_TASK_ID: usize = 64;
const MAX_HEADLINE_BYTES: usize = 4096;

/// What needs the person, and the window's reminder naming it, in the interface language.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct FailedTask {
    task: String,
    headline: String,
}

/// How a reminder reaches the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// The Dock icon bounces once.
    Bounce,
    /// No Dock icon to bounce: a system notification.
    Notify,
    Nothing,
}

fn reach(is_dock_hidden: bool, is_failure: bool, can_notify: bool) -> Reach {
    match (is_dock_hidden, is_failure && can_notify) {
        (false, _) => Reach::Bounce,
        (true, true) => Reach::Notify,
        (true, false) => Reach::Nothing,
    }
}

/// The Dock badge: `count` tasks that need the person, none for `null` or 0.
#[tauri::command]
pub(crate) fn attention_badge(app: AppHandle, count: Option<u32>) {
    let count = count
        .filter(|count| *count > 0)
        .map(|count| count.min(MAX_BADGE));
    if let Some(main) = window::main_window(&app)
        && let Err(error) = main.set_badge_count(count.map(i64::from))
    {
        tracing::debug!(%error, "could not badge the Dock icon");
    }
    native::set_unseen(&app, count.unwrap_or(0));
}

/// Something happened the person should look at; `failed` says what.
#[tauri::command]
pub(crate) fn attention_request(
    app: AppHandle,
    failed: Option<FailedTask>,
) -> Result<(), ApiError> {
    if let Some(failed) = &failed {
        check(failed)?;
    }
    match reach(dock::is_hidden(&app), failed.is_some(), can_notify(&app)) {
        Reach::Bounce => {
            if let Some(main) = window::main_window(&app)
                && let Err(error) =
                    main.request_user_attention(Some(UserAttentionType::Informational))
            {
                tracing::debug!(%error, "could not bounce the Dock icon");
            }
        }
        Reach::Notify => {
            if let Some(failed) = failed {
                notify(&app, &failed);
            }
        }
        Reach::Nothing => {}
    }
    Ok(())
}

fn check(failed: &FailedTask) -> Result<(), ApiError> {
    let is_task_valid = (1..=MAX_TASK_ID).contains(&failed.task.len())
        && failed
            .task
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    if !is_task_valid {
        return Err(ApiError::invalid_request("the task id is not one"));
    }
    if failed.headline.trim().is_empty() || failed.headline.len() > MAX_HEADLINE_BYTES {
        return Err(ApiError::invalid_request(
            "the headline is empty or too long",
        ));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn can_notify(app: &AppHandle) -> bool {
    app.try_state::<NativeState>()
        .is_some_and(|state| state.can_notify())
}

#[cfg(not(target_os = "macos"))]
fn can_notify(_app: &AppHandle) -> bool {
    false
}

#[cfg(target_os = "macos")]
fn notify(app: &AppHandle, failed: &FailedTask) {
    let language = app.state::<NativeState>().language();
    crate::system_notice::show(crate::system_notice::needs_you(
        &failed.task,
        &failed.headline,
        language,
    ));
}

#[cfg(not(target_os = "macos"))]
fn notify(_app: &AppHandle, _failed: &FailedTask) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_bounces_the_dock_icon_or_becomes_a_notification_without_one() {
        assert_eq!(reach(false, true, true), Reach::Bounce);
        assert_eq!(reach(false, false, false), Reach::Bounce);
        assert_eq!(reach(true, true, true), Reach::Notify);
        assert_eq!(
            reach(true, true, false),
            Reach::Nothing,
            "a build that can't notify"
        );
        assert_eq!(reach(true, false, true), Reach::Nothing);
    }

    #[test]
    fn takes_only_a_task_id_and_a_headline_that_fit() {
        let failed = |task: &str, headline: &str| FailedTask {
            task: task.to_owned(),
            headline: headline.to_owned(),
        };
        assert!(check(&failed("t7k2", "「部署腳本」失敗了")).is_ok());
        assert!(check(&failed("", "x")).is_err());
        assert!(check(&failed("../t7k2", "x")).is_err());
        assert!(check(&failed(&"t".repeat(65), "x")).is_err());
        assert!(check(&failed("t7k2", "  ")).is_err());
        assert!(check(&failed("t7k2", &"x".repeat(4097))).is_err());
    }
}
