//! The helper process: one desktop app of one account as an app of its own. It has no main window,
//! no menu bar extra and no single-instance hand-over; only the desktop windows, their
//! commands, a small menu bar, the Dock icon, and its socket for Claude Manager.

use std::process::ExitCode;
use std::sync::Arc;

use cm_client::{ConnectOptions, Paths};
use cm_model::{DesktopApp, Language, LanguagePreference};
use cm_proto::ClientKind;
use tauri::menu::{Menu, MenuBuilder, SubmenuBuilder, WINDOW_SUBMENU_ID};
use tauri::webview::PageLoadEvent;
use tauri::{ActivationPolicy, App, AppHandle, Manager, RunEvent, Wry};

use super::server::{self, HelperHost, ListenError, Listening};
use super::{HostLaunch, short_id};
use crate::desktop::status::AppKey;
use crate::desktop::{self, DesktopIcons, DesktopSessions, icon_store};
use crate::link::DaemonLink;
use crate::menu::Label;
use crate::operated::Operated;
use crate::paths::ShellPaths;
use crate::{logging, navigation, operated};

pub(crate) fn run(mut context: tauri::Context<Wry>, launch: HostLaunch) -> ExitCode {
    let HostLaunch { key, language } = launch;
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("Claude: cannot locate Claude Manager's data: {error}");
            return ExitCode::FAILURE;
        }
    };
    let listening = match server::listen(&paths.run_dir(), key) {
        Ok(listening) => listening,
        // Claude Manager reaches the helper that already runs.
        Err(ListenError::Taken) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Claude: {error}");
            return ExitCode::FAILURE;
        }
    };
    // Quitting ends the process without unwinding, so the socket goes on `Exit`.
    let socket = super::socket_path(&paths.run_dir(), key);
    // Only desktop windows, made by the session.
    context.config_mut().app.windows.clear();
    let host = Arc::new(HelperHost::new(key));
    let language =
        language.unwrap_or_else(|| crate::native::system_language(LanguagePreference::System));
    let log_dir = ShellPaths::from_env().log_dir;
    let setup_host = Arc::clone(&host);
    let built = tauri::Builder::default()
        .plugin(logging::plugin(log_dir, &log_name(key)))
        .plugin(navigation::guard())
        // The folder picker's "other folder" opens the system's own dialog.
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(DesktopSessions::hosted(host.statuses()))
        .manage(DesktopIcons::default())
        .manage(desktop::PageLanguage(language))
        .manage(Operated::default())
        .manage(Arc::clone(&host))
        // Every command `capabilities/desktop.json` grants a desktop window.
        .invoke_handler(tauri::generate_handler![
            desktop::commands::desktop_window_attach,
            desktop::commands::desktop_frame_done,
            desktop::shared_frames::command::desktop_frame_fallback,
            desktop::commands::desktop_input,
            desktop::commands::desktop_paste,
            desktop::commands::desktop_window_command,
            desktop::sound::commands::desktop_sound_attach,
            desktop::sound::commands::desktop_sound_report,
            desktop::sound::commands::desktop_sound_mute,
            desktop::picker::commands::desktop_picker_places,
            desktop::picker::commands::desktop_picker_list,
            desktop::picker::commands::desktop_picker_linux_list,
            desktop::picker::commands::desktop_picker_make_folder,
            desktop::picker::commands::desktop_picker_browse,
            desktop::picker::commands::desktop_picker_answer,
            desktop::commands::desktop_end_grant,
        ])
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started {
                desktop::page_started(webview.app_handle(), webview.label());
            }
        })
        .setup(move |app| setup(app, &paths, language, listening, setup_host))
        .build(context);
    let mut app = match built {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(%error, "the desktop helper could not start");
            return ExitCode::FAILURE;
        }
    };
    // No Dock icon until it shows the account's: the bundle is a background app
    // (`LSUIElement`) and becomes a regular one once its icon is set.
    app.set_activation_policy(ActivationPolicy::Accessory);
    app.run(move |app, event| match event {
        // A click on the Dock icon: the windows come up, or Linux shows its main one.
        RunEvent::Reopen { .. } => open_again(app, key),
        // The helper goes with its session (`server`), which outlasts the last window a moment.
        RunEvent::ExitRequested {
            code: None, api, ..
        } => api.prevent_exit(),
        RunEvent::Exit => {
            desktop::shut_down(app);
            if let Some(socket) = &socket {
                let _ = std::fs::remove_file(socket);
            }
        }
        _ => {}
    });
    ExitCode::SUCCESS
}

fn setup(
    app: &mut App<Wry>,
    paths: &Paths,
    language: Language,
    listening: Listening,
    host: Arc<HelperHost>,
) -> Result<(), Box<dyn std::error::Error>> {
    cm_client::warn_about_ignored_overrides();
    let handle = app.handle().clone();
    let key = host.key();
    handle.set_menu(menu(&handle, key.app, language)?)?;
    // Never starts or replaces the daemon, and is not Claude Manager's window to the daemon.
    let link = DaemonLink::new(
        ConnectOptions::existing(ClientKind::Cli, paths.socket()),
        None,
        cm_client::is_remote_daemon(),
    );
    app.manage(link.clone());
    icon_store::follow(&handle, &link);
    operated::follow(&handle, &link);
    link.start();
    icon_store::show_cached(&handle, key);
    handle.set_activation_policy(ActivationPolicy::Regular)?;
    icon_store::refresh(&handle, key);
    tauri::async_runtime::spawn(server::serve(handle.clone(), listening, host));
    let opener = handle.clone();
    tauri::async_runtime::spawn(async move {
        let (Some(sessions), Some(link)) = (
            opener.try_state::<DesktopSessions>(),
            opener.try_state::<DaemonLink>(),
        ) else {
            return;
        };
        // A failure is the session's status, which ends the helper.
        let _ = sessions.open(&opener, &link, key).await;
    });
    tracing::info!(instance = %key.instance, app = %key.app, version = %handle.package_info().version, "the desktop helper started");
    Ok(())
}

/// Beside the others', for the daemon's feedback and diagnostics, which read `desktop-*.log`.
fn log_name(key: AppKey) -> String {
    let app = match key.app {
        DesktopApp::Claude => "",
        DesktopApp::Chrome => "chrome-",
    };
    format!("desktop-{app}{}", short_id(key.instance))
}

fn open_again(app: &AppHandle, key: AppKey) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (Some(sessions), Some(link)) = (
            app.try_state::<DesktopSessions>(),
            app.try_state::<DaemonLink>(),
        ) else {
            return;
        };
        if let Err(error) = sessions.open(&app, &link, key).await {
            tracing::info!(code = %error.code, "could not bring the desktop app forward");
        }
    });
}

/// The app menu and the Window menu, which lists the windows; Claude Desktop and Google Chrome
/// have their own menus inside their windows.
fn menu(app: &AppHandle, kind: DesktopApp, language: Language) -> tauri::Result<Menu<Wry>> {
    let text = |label: Label| label.text(language);
    let (name, hide, quit) = match kind {
        DesktopApp::Claude => ("Claude", Label::HideDesktop, Label::QuitDesktop),
        DesktopApp::Chrome => ("Chrome", Label::HideChrome, Label::QuitChrome),
    };
    let app_menu = SubmenuBuilder::new(app, name)
        .hide_with_text(text(hide))
        .hide_others_with_text(text(Label::HideOthers))
        .show_all_with_text(text(Label::ShowAll))
        .separator()
        .quit_with_text(text(quit))
        .build()?;
    let window = SubmenuBuilder::with_id(app, WINDOW_SUBMENU_ID, text(Label::Window))
        .minimize_with_text(text(Label::Minimize))
        .maximize_with_text(text(Label::Zoom))
        .separator()
        .bring_all_to_front_with_text(text(Label::BringAllToFront))
        .build()?;
    MenuBuilder::new(app).items(&[&app_menu, &window]).build()
}
