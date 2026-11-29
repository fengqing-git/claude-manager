//! Finding the application or window Claude names.

use super::ToolError;
use crate::context::Context;
use crate::platform::{AppInfo, Desktop, PlatformError, UiTarget, WindowInfo};

/// Runs `work` on the desktop and folds both failure kinds into a tool error.
pub(super) async fn on_desktop<T, F>(context: &Context, work: F) -> Result<T, ToolError>
where
    T: Send + 'static,
    F: FnOnce(&mut dyn Desktop) -> Result<T, PlatformError> + Send + 'static,
{
    Ok(context.desktop.call(work).await??)
}

/// The running application `name` stands for: a pid, or a name, bundle id or path matched
/// exactly first and then as a unique part.
pub(super) async fn find_app(context: &Context, name: &str) -> Result<AppInfo, ToolError> {
    let apps = on_desktop(context, |desktop| desktop.apps()).await?;
    pick_app(apps, name)
}

fn pick_app(apps: Vec<AppInfo>, name: &str) -> Result<AppInfo, ToolError> {
    let wanted = name.trim().to_lowercase();
    if wanted.is_empty() {
        return Err(ToolError::Invalid("`app` is empty".to_owned()));
    }
    if let Ok(pid) = wanted.parse::<u32>()
        && let Some(app) = apps.iter().find(|app| app.pid == pid)
    {
        return Ok(app.clone());
    }
    let names = |app: &AppInfo| -> Vec<String> {
        let stem = app.path.as_deref().map(|path| {
            std::path::Path::new(path)
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
        [
            Some(app.name.clone()),
            app.id.clone(),
            app.path.clone(),
            stem,
        ]
        .into_iter()
        .flatten()
        .map(|name| name.to_lowercase())
        .collect()
    };
    if let Some(app) = apps.iter().find(|app| names(app).contains(&wanted)) {
        return Ok(app.clone());
    }
    let partial: Vec<&AppInfo> = apps
        .iter()
        .filter(|app| {
            names(app)
                .iter()
                .any(|candidate| candidate.contains(&wanted))
        })
        .collect();
    match partial.as_slice() {
        [app] => Ok((*app).clone()),
        [] => Err(ToolError::Invalid(format!(
            "no running application matches `{name}`; the `apps` tool lists them"
        ))),
        several => Err(ToolError::Invalid(format!(
            "`{name}` matches several applications: {}",
            several
                .iter()
                .map(|app| format!("{} (pid {})", app.name, app.pid))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

pub(super) async fn window(context: &Context, id: u64) -> Result<WindowInfo, ToolError> {
    let windows = on_desktop(context, |desktop| desktop.windows()).await?;
    windows
        .into_iter()
        .find(|window| window.id == id)
        .ok_or_else(|| ToolError::Invalid(format!("no window {id}; the `windows` tool lists them")))
}

/// The application's frontmost window.
pub(super) async fn front_window(context: &Context, pid: u32) -> Result<WindowInfo, ToolError> {
    let windows = on_desktop(context, |desktop| desktop.windows()).await?;
    windows
        .into_iter()
        .find(|window| window.pid == pid && !window.is_minimized)
        .ok_or_else(|| ToolError::Invalid(format!("application {pid} has no visible window")))
}

/// The application in front, which keys and typed text reach.
pub(super) async fn frontmost(context: &Context) -> Option<AppInfo> {
    let apps = on_desktop(context, |desktop| desktop.apps()).await.ok()?;
    apps.into_iter().find(|app| app.is_active)
}

/// The process an interface target belongs to, so clicks on its elements can be checked.
pub(super) async fn ui_owner(context: &Context, target: &UiTarget) -> Option<u32> {
    match target {
        UiTarget::App(pid) => Some(*pid),
        UiTarget::Window(id) => window(context, *id).await.ok().map(|window| window.pid),
        UiTarget::Focused => frontmost(context).await.map(|app| app.pid),
    }
}

/// The interface tree root for these arguments: a window, an application, or the focus.
pub(super) async fn ui_target(
    context: &Context,
    app: Option<&str>,
    window: Option<u64>,
) -> Result<UiTarget, ToolError> {
    if let Some(window) = window {
        return Ok(UiTarget::Window(window));
    }
    if let Some(app) = app {
        // A pid is taken as it is: background helpers have interfaces too.
        if let Ok(pid) = app.trim().parse::<u32>() {
            return Ok(UiTarget::App(pid));
        }
        return Ok(UiTarget::App(find_app(context, app).await?.pid));
    }
    Ok(UiTarget::Focused)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(pid: u32, name: &str, id: &str) -> AppInfo {
        AppInfo {
            pid,
            name: name.into(),
            id: Some(id.into()),
            path: Some(format!("/Applications/{name}.app")),
            is_active: false,
        }
    }

    #[test]
    fn matches_exactly_before_partially() {
        let apps = vec![
            app(1, "Safari", "com.apple.Safari"),
            app(
                2,
                "Safari Technology Preview",
                "com.apple.SafariTechnologyPreview",
            ),
            app(3, "Notes", "com.apple.Notes"),
        ];
        assert_eq!(pick_app(apps.clone(), "safari").unwrap().pid, 1);
        assert_eq!(pick_app(apps.clone(), "com.apple.notes").unwrap().pid, 3);
        assert_eq!(pick_app(apps.clone(), "3").unwrap().pid, 3);
        assert_eq!(pick_app(apps.clone(), "Technology").unwrap().pid, 2);
        assert!(pick_app(apps.clone(), "com.apple").is_err());
        assert!(pick_app(apps, "Xcode").is_err());
    }

    #[test]
    fn matches_bundle_names_and_non_ascii_names_ignoring_case() {
        let apps = vec![app(1, "Safari", "com.apple.Safari"), app(2, "Éditeur", "")];
        assert_eq!(pick_app(apps.clone(), "Safari.app").unwrap().pid, 1);
        assert_eq!(
            pick_app(apps.clone(), "/Applications/Safari.app")
                .unwrap()
                .pid,
            1
        );
        assert_eq!(pick_app(apps.clone(), "éditeur").unwrap().pid, 2);
        assert!(pick_app(apps, "  ").is_err());
    }
}
