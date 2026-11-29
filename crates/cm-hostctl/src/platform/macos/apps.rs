//! Running applications through NSWorkspace and NSRunningApplication.

#![allow(unsafe_code)]

use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSApplicationActivationPolicy,
    NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{NSArray, NSError, NSString, NSURL};

use super::super::{AppInfo, AppTarget, LaunchRequest, PlatformError};
use super::{accessibility, main_loop, system};

/// LaunchServices answers once the app has started; a cold start of a big app is slow.
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(60);

/// Folders searched for `Name.app` when a launch names an app instead of a bundle id.
const APPLICATION_FOLDERS: [&str; 3] = [
    "/Applications",
    "/System/Applications",
    "/System/Applications/Utilities",
];

/// What identifies a running application, as plain data.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Identity {
    name: Option<String>,
    bundle_id: Option<String>,
    path: Option<String>,
}

/// Applications with a user interface: Dock apps and menu bar apps, which a developer may be
/// building too.
pub(super) fn list() -> Vec<AppInfo> {
    running()
        .into_iter()
        .filter(|app| app.activationPolicy() != NSApplicationActivationPolicy::Prohibited)
        .filter_map(|app| {
            let identity = identity(&app);
            Some(AppInfo {
                pid: u32::try_from(app.processIdentifier()).ok()?,
                name: identity.name.clone().unwrap_or_default(),
                id: identity.bundle_id,
                path: identity.path,
                is_active: app.isActive(),
            })
        })
        .collect()
}

pub(super) fn frontmost_pid() -> Option<i32> {
    main_loop::drain();
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

pub(super) fn is_running(pid: i32) -> bool {
    main_loop::drain();
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
        .is_some_and(|app| !app.isTerminated())
}

/// Pids of applications with a Dock presence.
pub(super) fn regular_pids() -> Vec<i32> {
    running()
        .into_iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .map(|app| app.processIdentifier())
        .collect()
}

pub(super) fn launch(request: &LaunchRequest) -> Result<u32, PlatformError> {
    let url = application_url(&request.app)?;
    let configuration = NSWorkspaceOpenConfiguration::configuration();
    let arguments: Vec<Retained<NSString>> = request
        .arguments
        .iter()
        .map(|argument| NSString::from_str(argument))
        .collect();
    configuration.setArguments(&NSArray::from_retained_slice(&arguments));
    configuration.setActivates(true);

    let (sender, replies) = mpsc::channel::<Result<u32, PlatformError>>();
    let handler = RcBlock::new(move |app: *mut NSRunningApplication, error: *mut NSError| {
        // SAFETY: LaunchServices passes either a live application or a live error, both
        // valid for the duration of this call.
        let (app, error) = unsafe { (app.as_ref(), error.as_ref()) };
        let result = match (app, error) {
            (Some(app), _) => u32::try_from(app.processIdentifier()).map_err(|_| {
                PlatformError::Failed("the app started without a process id".to_owned())
            }),
            (None, Some(error)) => Err(PlatformError::Failed(format!(
                "macOS could not open the app: {}",
                error.localizedDescription()
            ))),
            (None, None) => Err(PlatformError::Failed(
                "macOS could not open the app".to_owned(),
            )),
        };
        let _ = sender.send(result);
    });
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(
        &url,
        &configuration,
        Some(&handler),
    );
    main_loop::wait_for(&replies, LAUNCH_TIMEOUT).unwrap_or_else(|| {
        Err(PlatformError::Failed(
            "the app did not finish starting in time".to_owned(),
        ))
    })
}

/// Inside Claude Manager.app this program is registered as that app, and a foreground app
/// takes the front itself when it asks another one to come forward; background-only, it can't.
pub(super) fn stay_in_background() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm)
            .setActivationPolicy(NSApplicationActivationPolicy::Prohibited);
    }
}

pub(super) fn activate(target: &AppTarget) -> Result<(), PlatformError> {
    let app = resolve(target)?
        .into_iter()
        .next()
        .ok_or_else(|| not_found(target))?;
    if app.isHidden() {
        app.unhide();
    }
    // Since macOS 14 a background process may be refused activation; Accessibility's
    // AXFrontmost is not subject to that, so it goes first when allowed.
    let is_front_by_accessibility =
        system::has_accessibility() && accessibility::bring_to_front(app.processIdentifier());
    #[allow(deprecated)]
    let is_activated = app.activateWithOptions(
        NSApplicationActivationOptions::ActivateAllWindows
            | NSApplicationActivationOptions::ActivateIgnoringOtherApps,
    );
    if is_front_by_accessibility || is_activated {
        Ok(())
    } else {
        Err(PlatformError::Failed(
            "macOS did not bring the app to the front".to_owned(),
        ))
    }
}

pub(super) fn quit(target: &AppTarget, force: bool) -> Result<(), PlatformError> {
    let apps = resolve(target)?;
    if apps.is_empty() {
        return Err(not_found(target));
    }
    let refused: Vec<String> = apps
        .iter()
        .filter(|app| {
            let is_asked = if force {
                app.forceTerminate()
            } else {
                app.terminate()
            };
            !is_asked && !app.isTerminated()
        })
        .map(|app| {
            identity(app)
                .name
                .unwrap_or_else(|| app.processIdentifier().to_string())
        })
        .collect();
    if refused.is_empty() {
        Ok(())
    } else {
        Err(PlatformError::Failed(format!(
            "could not quit {}",
            refused.join(", ")
        )))
    }
}

/// Every running application, refreshed first: NSWorkspace updates its list through the main
/// run loop, which nothing else turns in this process.
fn running() -> Vec<Retained<NSRunningApplication>> {
    main_loop::drain();
    NSWorkspace::sharedWorkspace()
        .runningApplications()
        .to_vec()
}

/// The application `target` names.
fn resolve(target: &AppTarget) -> Result<Vec<Retained<NSRunningApplication>>, PlatformError> {
    let AppTarget::Pid(pid) = target;
    let pid = i32::try_from(*pid).map_err(|_| not_found(target))?;
    main_loop::drain();
    Ok(
        NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
            .into_iter()
            .collect(),
    )
}

fn not_found(target: &AppTarget) -> PlatformError {
    let AppTarget::Pid(pid) = target;
    PlatformError::NotFound(format!("application with process id {pid}"))
}

fn identity(app: &NSRunningApplication) -> Identity {
    let path_of =
        |url: Option<Retained<NSURL>>| url.and_then(|url| url.path()).map(|path| path.to_string());
    Identity {
        name: app.localizedName().map(|name| name.to_string()),
        bundle_id: app.bundleIdentifier().map(|id| id.to_string()),
        path: path_of(app.bundleURL()),
    }
}

/// The bundle to open: a path to a .app, a bundle id, or the name of an app in the usual
/// folders.
fn application_url(app: &str) -> Result<Retained<NSURL>, PlatformError> {
    let app = app.trim();
    if app.is_empty() {
        return Err(PlatformError::NotFound("an app to open".to_owned()));
    }
    if app.contains('/') {
        let path = Path::new(app);
        if !path.is_absolute() {
            return Err(PlatformError::Failed(format!(
                "`{app}` is not an absolute path"
            )));
        }
        if !path.join("Contents").is_dir() {
            return Err(PlatformError::NotFound(format!("application bundle {app}")));
        }
        return Ok(NSURL::fileURLWithPath(&NSString::from_str(app)));
    }
    if let Some(url) = NSWorkspace::sharedWorkspace()
        .URLForApplicationWithBundleIdentifier(&NSString::from_str(app))
    {
        return Ok(url);
    }
    let file_name = if app.to_lowercase().ends_with(".app") {
        app.to_owned()
    } else {
        format!("{app}.app")
    };
    if file_name.starts_with('.') {
        return Err(PlatformError::NotFound(format!("application `{app}`")));
    }
    APPLICATION_FOLDERS
        .iter()
        .map(|folder| Path::new(folder).join(&file_name))
        .find(|candidate| candidate.join("Contents").is_dir())
        .map(|candidate| NSURL::fileURLWithPath(&NSString::from_str(&candidate.to_string_lossy())))
        .ok_or_else(|| PlatformError::NotFound(format!("application `{app}`")))
}
