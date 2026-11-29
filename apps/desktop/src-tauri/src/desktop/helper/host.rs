//! The helper process: one account's desktop app as an app of its own. It has no main window,
//! no menu bar extra and no single-instance hand-over; only the desktop windows, their
//! commands, a small menu bar, the Dock icon, and its socket for Claude Manager.

use std::process::ExitCode;
use std::sync::Arc;

use cm_client::{ConnectOptions, Paths};
use cm_model::{Language, LanguagePreference};
use cm_proto::ClientKind;
use tauri::menu::{Menu, MenuBuilder, SubmenuBuilder, WINDOW_SUBMENU_ID};
use tauri::webview::PageLoadEvent;
use tauri::{ActivationPolicy, App, AppHandle, Manager, RunEvent, Wry};

use super::server::{self, HelperHost, ListenError, Listening};
use super::{HostLaunch, short_id};
use crate::desktop::{self, DesktopIcons, DesktopSessions, icon_store};
use crate::link::DaemonLink;
use crate::menu::Label;
use crate::paths::ShellPaths;
use crate::{logging, navigation};

pub(crate) fn run(mut context: tauri::Context<Wry>, launch: HostLaunch) -> ExitCode {
    let HostLaunch { instance, language } = launch;
    let paths = match Paths::from_env() {
        Ok(paths) => paths,
        Err(error) => {
            eprintln!("Claude: cannot locate Claude Manager's data: {error}");
            return ExitCode::FAILURE;
        }
    };
    let listening = match server::listen(&paths.run_dir(), instance) {
        Ok(listening) => listening,
        // Claude Manager reaches the helper that already runs.
        Err(ListenError::Taken) => return ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Claude: {error}");
            return ExitCode::FAILURE;
        }
    };
    // Quitting ends the process without unwinding, so the socket goes on `Exit`.
    let socket = super::socket_path(&paths.run_dir(), instance);
    // Only desktop windows, made by the session.
    context.config_mut().app.windows.clear();
    let host = Arc::new(HelperHost::new(instance));
    let language =
        language.unwrap_or_else(|| crate::native::system_language(LanguagePreference::System));
    let log_dir = ShellPaths::from_env().log_dir;
    let setup_host = Arc::clone(&host);
    let built = tauri::Builder::default()
        .plugin(logging::plugin(
            log_dir,
            &format!("desktop-{}", short_id(instance)),
        ))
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
        .manage(Arc::clone(&host))
        // Every command `capabilities/desktop.json` grants a desktop window.
        .invoke_handler(tauri::generate_handler![
            desktop::commands::desktop_window_attach,
            desktop::commands::desktop_frame_done,
            desktop::commands::desktop_input,
            desktop::commands::desktop_paste,
            desktop::commands::desktop_window_command,
            desktop::picker::commands::desktop_picker_places,
            desktop::picker::commands::desktop_picker_list,
            desktop::picker::commands::desktop_picker_linux_list,
            desktop::picker::commands::desktop_picker_make_folder,
            desktop::picker::commands::desktop_picker_browse,
            desktop::picker::commands::desktop_picker_answer,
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
        RunEvent::Reopen { .. } => open_again(app, instance),
        // Closing the last window leaves Claude Desktop running, as a Mac app's does.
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
    let instance = host.instance();
    handle.set_menu(menu(&handle, language)?)?;
    // Never starts or replaces the daemon, and is not Claude Manager's window to the daemon.
    let link = DaemonLink::new(
        ConnectOptions::existing(ClientKind::Cli, paths.socket()),
        None,
    );
    app.manage(link.clone());
    icon_store::follow(&handle, &link);
    link.start();
    icon_store::show_cached(&handle, instance);
    handle.set_activation_policy(ActivationPolicy::Regular)?;
    icon_store::refresh(&handle, instance);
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
        let _ = sessions.open(&opener, &link, instance).await;
    });
    tracing::info!(%instance, version = %handle.package_info().version, "the desktop helper started");
    Ok(())
}

fn open_again(app: &AppHandle, instance: cm_model::InstanceId) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        let (Some(sessions), Some(link)) = (
            app.try_state::<DesktopSessions>(),
            app.try_state::<DaemonLink>(),
        ) else {
            return;
        };
        if let Err(error) = sessions.open(&app, &link, instance).await {
            tracing::info!(code = %error.code, "could not bring the desktop app forward");
        }
    });
}

/// The app menu and the Window menu, which lists the windows; Claude Desktop has its own
/// menu inside its window.
fn menu(app: &AppHandle, language: Language) -> tauri::Result<Menu<Wry>> {
    let text = |label: Label| label.text(language);
    let app_menu = SubmenuBuilder::new(app, "Claude")
        .hide_with_text(text(Label::HideDesktop))
        .hide_others_with_text(text(Label::HideOthers))
        .show_all_with_text(text(Label::ShowAll))
        .separator()
        .quit_with_text(text(Label::QuitDesktop))
        .build()?;
    let window = SubmenuBuilder::with_id(app, WINDOW_SUBMENU_ID, text(Label::Window))
        .minimize_with_text(text(Label::Minimize))
        .maximize_with_text(text(Label::Zoom))
        .separator()
        .bring_all_to_front_with_text(text(Label::BringAllToFront))
        .build()?;
    MenuBuilder::new(app).items(&[&app_menu, &window]).build()
}
