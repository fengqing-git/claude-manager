//! The program of one linked window, put together from the app's own parts but with none that
//! act for this computer: no background service of its own, no tray, notifications, updates,
//! voice input or login item, and only the commands [`commands`] lists.

use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use cm_client::{ConnectOptions, HeldLinkedWindow, Paths, take_linked_window};
use cm_proto::{ApiError, ClientKind};
#[cfg(target_os = "macos")]
use tauri::LogicalPosition;
use tauri::utils::config::WindowConfig;
use tauri::webview::PageLoadEvent;
use tauri::{App, AppHandle, Manager, RunEvent, WebviewWindowBuilder, WindowEvent, Wry};
use tauri_plugin_window_state::StateFlags;
use tokio::sync::{Notify, mpsc};

use super::commands::{self, WindowInfo};
use super::parent::{COME_FORWARD, QUIT};
use crate::commands::dropped::{self, DroppedPaths};
use crate::desktop::{self, DesktopSessions};
use crate::lifecycle::{self, Lifecycle};
use crate::link::DaemonLink;
use crate::menu::{self, MenuCommand};
use crate::native::{self, NativeState};
use crate::shell::{forward_connection_state, link_options};
use crate::streams::chat::ChatWatches;
use crate::streams::logs::LogTails;
use crate::streams::terminal::Terminals;
use crate::{browser_chrome, logging, navigation, plugin_ui, update, window};

/// Its own place in the app's data folder for the log, the window's size and what WebView2
/// keeps while it is open.
const FOLDER: &str = "linked-window";
const LOG_FILE: &str = "linked-window";
const WINDOW_STATE_FILE: &str = "window-state.json";
#[cfg(windows)]
const WEBVIEW_FOLDER: &str = "webview";
const TAKE_LIMIT: Duration = Duration::from_secs(10);
/// How long the window may take to close before its program ends itself.
const END_LIMIT: Duration = Duration::from_secs(3);

/// The person is done with the window, however they said so.
#[derive(Clone, Default)]
pub(crate) struct Closing(Arc<Notify>);

impl Closing {
    pub(super) fn by_person(&self) {
        self.0.notify_one();
    }
}

/// Opens the window `id`, which this computer's daemon must know and nobody have taken yet.
/// Without one, nothing opens.
pub(crate) fn run(mut context: tauri::Context<Wry>, id: &str) -> ExitCode {
    let prepared = take(id).and_then(|held| Ok((held, folder()?)));
    let (held, folder) = match prepared {
        Ok(prepared) => prepared,
        Err(error) => {
            eprintln!("This linked window can't be opened: {}", error.message);
            return ExitCode::FAILURE;
        }
    };
    let windows = std::mem::take(&mut context.config_mut().app.windows);
    let Some(main) = windows
        .into_iter()
        .find(|window| window.label == window::MAIN)
    else {
        eprintln!("This linked window can't be opened: it has no configuration");
        return ExitCode::FAILURE;
    };
    let language = native::system_language(held.window().language);
    let window_state = tauri_plugin_window_state::Builder::new()
        .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
        .with_filter(|label| !desktop::is_desktop_window(label))
        .with_filename(folder.join(WINDOW_STATE_FILE).to_string_lossy());
    let builder = tauri::Builder::default();
    // Whether it comes forward is Claude Manager's to say: only when the person is there.
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(false);
    #[cfg(windows)]
    let builder = builder
        .manage(desktop::shared_frames::SharedFrames::from_env())
        .channel_interceptor(desktop::shared_frames::intercept);
    // Logs WebView2's failed processes, and tells its pages when their window leaves the screen:
    // wry and Tauri leave both unheard.
    #[cfg(windows)]
    let builder = builder
        .plugin(crate::webview_failure::plugin())
        .plugin(crate::page_sight::plugin());
    let closing = Closing::default();
    let built = builder
        .plugin(window_state.build())
        .plugin(logging::plugin(Some(folder.clone()), LOG_FILE))
        .plugin(navigation::guard())
        .plugin(plugin_ui::plugin())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_opener::Builder::new()
                .open_js_links_on_click(false)
                .build(),
        )
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(WindowInfo::from(held.window()))
        .manage(closing.clone())
        .manage(update::LaunchGate::decide(true))
        .manage(Lifecycle::linked())
        .manage(NativeState::quiet(language))
        .manage(Terminals::new())
        .manage(LogTails::new())
        .manage(ChatWatches::new())
        .manage(DroppedPaths::default())
        .manage(DesktopSessions::new())
        .manage(desktop::PendingPages::default())
        .invoke_handler(commands::handler())
        .on_menu_event(|app, event| choose(app, event.id().as_ref()))
        .on_window_event(|window, event| {
            if matches!(event, WindowEvent::Destroyed) {
                desktop::window_closed(window.app_handle(), window.label());
            }
        })
        .on_window_event(dropped::on_window_event)
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Started {
                crate::streams::close_window_streams(webview.app_handle(), webview.label());
                desktop::page_started(webview.app_handle(), webview.label());
            }
        })
        .setup(move |app| setup(app, &main, &folder, held, closing))
        .build(context);
    match built {
        Ok(app) => {
            app.run(on_run_event);
            ExitCode::SUCCESS
        }
        Err(error) => {
            tracing::error!(%error, "the linked window could not start");
            eprintln!("This linked window can't be opened: {error}");
            ExitCode::FAILURE
        }
    }
}

fn take(id: &str) -> Result<HeldLinkedWindow, ApiError> {
    tauri::async_runtime::block_on(async {
        tokio::time::timeout(TAKE_LIMIT, take_linked_window(id))
            .await
            .unwrap_or_else(|_elapsed| Err(ApiError::disconnected()))
    })
}

fn folder() -> Result<PathBuf, ApiError> {
    let internal = |error: cm_platform::PathsError| ApiError::internal(error.to_string());
    let folder = Paths::from_env().map_err(internal)?.data_dir().join(FOLDER);
    cm_platform::create_private_dir(&folder).map_err(internal)?;
    Ok(folder)
}

fn setup(
    app: &mut App<Wry>,
    config: &WindowConfig,
    #[cfg_attr(not(windows), allow(unused_variables))] folder: &Path,
    held: HeldLinkedWindow,
    closing: Closing,
) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let defaults = ConnectOptions::from_env(ClientKind::Gui).map_err(|error| error.message)?;
    let link = DaemonLink::new(link_options(defaults, true, false), None, true);
    app.manage(link.clone());

    let language = handle.state::<NativeState>().language();
    menu::install_for_linked_window(&handle, language)?;
    window::disable_automatic_tabbing();
    // Nothing the other computer shows stays here once the window is gone.
    let builder = WebviewWindowBuilder::from_config(app, config)?
        .title(&held.window().title)
        .theme(plugin_ui::theme(Some(held.window().appearance)))
        .incognito(true);
    // In the middle of the strip that says whose computer this is (`--window-top` in the
    // page's `tokens.css`).
    #[cfg(target_os = "macos")]
    let builder = builder.traffic_light_position(LogicalPosition::new(20.0, 22.0));
    #[cfg(windows)]
    let builder = builder.data_directory(folder.join(WEBVIEW_FOLDER));
    let main = builder.build()?;
    let asked = closing.clone();
    main.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            asked.by_person();
        }
    });
    browser_chrome::tame(&main);
    #[cfg(windows)]
    crate::system_menu::keep_keys_out(&main);

    tauri::async_runtime::spawn(last(handle.clone(), held, closing, orders()));
    link.start();
    forward_connection_state(&handle, &link);
    lifecycle::reveal_without_first_paint(&handle);
    tracing::info!("a linked window opened");
    Ok(())
}

/// What Claude Manager, which started this program, says.
#[derive(Debug, PartialEq, Eq)]
enum Order {
    ComeForward,
    Quit,
}

fn read_order(line: &str) -> Option<Order> {
    match line.trim() {
        COME_FORWARD => Some(Order::ComeForward),
        QUIT => Some(Order::Quit),
        _ => None,
    }
}

/// Its orders, from the standard input; they end once Claude Manager is gone.
fn orders() -> mpsc::UnboundedReceiver<Order> {
    let (sender, orders) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new()
        .name("orders".to_owned())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if let Some(order) = read_order(&line)
                    && sender.send(order).is_err()
                {
                    break;
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not listen to Claude Manager");
    }
    orders
}

/// Keeps the window until somebody ends it: the person, Claude Manager, or this computer's
/// daemon for the plugin. Then the program ends, even when the window hangs.
async fn last(
    app: AppHandle,
    mut held: HeldLinkedWindow,
    closing: Closing,
    mut orders: mpsc::UnboundedReceiver<Order>,
) {
    let is_by_person = loop {
        tokio::select! {
            () = held.ended() => break false,
            () = closing.0.notified() => break true,
            order = orders.recv() => match order {
                Some(Order::ComeForward) => lifecycle::reveal_when_painted(&app),
                Some(Order::Quit) => break true,
                None => break false,
            },
        }
    };
    std::thread::spawn(|| {
        std::thread::sleep(END_LIMIT);
        std::process::exit(0);
    });
    tracing::info!(is_by_person, "the linked window closes");
    window::hide(&app);
    if is_by_person {
        held.close().await;
    } else {
        drop(held);
    }
    app.exit(0);
}

fn choose(app: &AppHandle<Wry>, id: &str) {
    match MenuCommand::parse(id) {
        Some(MenuCommand::Quit | MenuCommand::QuitAndStopAll | MenuCommand::CloseWindow) => {
            app.state::<Closing>().by_person();
        }
        _ => menu::handle(app, id),
    }
}

fn on_run_event(app: &AppHandle<Wry>, event: RunEvent) {
    match event {
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => window::reveal(app),
        RunEvent::ExitRequested {
            code: None, api, ..
        } => {
            api.prevent_exit();
            app.state::<Closing>().by_person();
        }
        RunEvent::Exit => desktop::shut_down(app),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn understands_claude_managers_orders_and_nothing_else() {
        assert_eq!(read_order("front\n"), Some(Order::ComeForward));
        assert_eq!(read_order("quit\r\n"), Some(Order::Quit));
        for other in ["", "QUIT", "quit now", "--socket"] {
            assert_eq!(read_order(other), None, "{other:?}");
        }
    }
}
