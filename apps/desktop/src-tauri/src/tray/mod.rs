//! The menu bar extra: every account with its state, the tasks that need the person while the
//! Dock icon is hidden, phone remote control, Open, Do Not Disturb, Stop All, and Quit. Shown
//! while the "menu bar" preference is on; it lives on even when the window is hidden. While
//! someone else operates this computer it is there in any case, and says so first (`session`).

mod model;
mod quiet;
mod remote;
mod session;
mod terminals;
mod unseen;

use std::sync::{Mutex, PoisonError};

use cm_model::Language;
use tauri::image::Image;
use tauri::menu::{Menu, MenuBuilder, MenuItem, MenuItemBuilder, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, Manager, Runtime};

pub(crate) use self::model::TrayModel;
use self::model::{Account, AccountState};
use self::quiet::Quiet;
use self::remote::RemoteSummary;
pub(crate) use self::session::OperatorRow;
use crate::dock;
use crate::link::DaemonLink;
use crate::menu::{Label, MenuCommand};

const TRAY_ID: &str = "main";
/// The menu bar draws it 18 pt tall: 36 px, pixel for pixel on Retina displays.
#[cfg(any(not(windows), test))]
const TEMPLATE_ICON: &[u8] = include_bytes!("../../icons/tray.png");
/// The notification area shows its image as it is, on light and dark taskbars alike, so it gets
/// the app icon instead of the template, drawn for each size: 16 px at 100 % scaling.
#[cfg(any(windows, test))]
const WINDOWS_ICONS: [(u32, &[u8]); 6] = [
    (16, include_bytes!("../../icons/tray-windows/16.png")),
    (20, include_bytes!("../../icons/tray-windows/20.png")),
    (24, include_bytes!("../../icons/tray-windows/24.png")),
    (32, include_bytes!("../../icons/tray-windows/32.png")),
    (40, include_bytes!("../../icons/tray-windows/40.png")),
    (48, include_bytes!("../../icons/tray-windows/48.png")),
];
/// While someone else operates this computer: in its own colours, also in the menu bar, as high
/// as the template and wider.
#[cfg(any(not(windows), test))]
const OPERATED_ICON: &[u8] = include_bytes!("../../icons/tray-operated.png");
#[cfg(any(windows, test))]
const OPERATED_WINDOWS_ICONS: [(u32, &[u8]); 6] = [
    (
        16,
        include_bytes!("../../icons/tray-operated-windows/16.png"),
    ),
    (
        20,
        include_bytes!("../../icons/tray-operated-windows/20.png"),
    ),
    (
        24,
        include_bytes!("../../icons/tray-operated-windows/24.png"),
    ),
    (
        32,
        include_bytes!("../../icons/tray-operated-windows/32.png"),
    ),
    (
        40,
        include_bytes!("../../icons/tray-operated-windows/40.png"),
    ),
    (
        48,
        include_bytes!("../../icons/tray-operated-windows/48.png"),
    ),
];

/// What the icon looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Plain,
    /// Something waits for the person: a phone asking to pair, a new one signed in, or tasks
    /// while the Dock icon is hidden.
    Dot,
    /// Someone else operates this computer, which nothing else outweighs.
    Operated,
}

impl Look {
    /// macOS draws the template in the menu bar's own colour.
    fn is_template(self) -> bool {
        self != Self::Operated
    }
}

/// The look on screen, so the icon is replaced only when that changes.
static LOOK: Mutex<Look> = Mutex::new(Look::Plain);

/// Puts `look` in its place; whether that changed.
fn look_changed(look: Look) -> bool {
    let mut shown = LOOK.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::replace(&mut *shown, look) != look
}

/// Whether the extra is in the menu bar, as a way back to a closed window.
#[cfg(target_os = "macos")]
pub(crate) fn is_shown<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.tray_by_id(TRAY_ID).is_some()
}

/// Shows, updates, or removes the extra to match `model`.
pub(crate) fn sync<R: Runtime>(
    app: &AppHandle<R>,
    model: &TrayModel,
    language: Language,
) -> tauri::Result<()> {
    let operator = operator_row(model);
    if model.is_wanted != Some(true) && operator.is_none() {
        app.remove_tray_by_id(TRAY_ID);
        return Ok(());
    }
    if model.is_connected && model.remote == remote::Remote::Unknown {
        remote::ask_status_once(app, model.snapshots);
    }
    if model.is_connected {
        terminals::ask_hosts_once(app, model.snapshots);
    }
    let unseen = unseen::shown(model.unseen, dock::is_hidden(app));
    let menu = build_menu(app, model, unseen, language)?;
    let waits = unseen.is_some()
        || remote_rows(model)
            .is_some_and(|summary| summary.asking.is_some() || summary.has_new_phone);
    let look = match (operator, waits) {
        (Some(_), _) => Look::Operated,
        (None, true) => Look::Dot,
        (None, false) => Look::Plain,
    };
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        tray.set_menu(Some(menu))?;
        if look_changed(look) {
            tray.set_icon_with_as_template(Some(icon(app, look)?), look.is_template())?;
        }
        return tray.set_tooltip(Some(tooltip(model, language)));
    }
    look_changed(look);
    create(app, menu, look, &tooltip(model, language)).map(|_tray| ())
}

/// The platform's drawing for `look`.
fn icon<R: Runtime>(app: &AppHandle<R>, look: Look) -> tauri::Result<Image<'static>> {
    let icon = Image::from_bytes(drawing(app, look))?;
    Ok(if look == Look::Dot {
        remote::with_dot(&icon)
    } else {
        icon
    })
}

fn create<R: Runtime>(
    app: &AppHandle<R>,
    menu: Menu<R>,
    look: Look,
    tooltip: &str,
) -> tauri::Result<TrayIcon<R>> {
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon(app, look)?)
        .icon_as_template(look.is_template())
        .tooltip(tooltip)
        .menu(&menu)
        .show_menu_on_left_click(true)
        .build(app)
}

#[cfg(not(windows))]
fn drawing<R: Runtime>(_app: &AppHandle<R>, look: Look) -> &'static [u8] {
    if look == Look::Operated {
        OPERATED_ICON
    } else {
        TEMPLATE_ICON
    }
}

/// The notification area is on the primary display's taskbar, so its scaling decides the size.
#[cfg(windows)]
fn drawing<R: Runtime>(app: &AppHandle<R>, look: Look) -> &'static [u8] {
    let scale = app
        .primary_monitor()
        .ok()
        .flatten()
        .map_or(1.0, |monitor| monitor.scale_factor());
    windows_icon(look, scale)
}

/// The smallest drawing that fills the notification area's icon at `scale`, else the largest.
#[cfg(any(windows, test))]
fn windows_icon(look: Look, scale: f64) -> &'static [u8] {
    let wanted = (16.0 * scale).round();
    let drawings = if look == Look::Operated {
        &OPERATED_WINDOWS_ICONS
    } else {
        &WINDOWS_ICONS
    };
    let [.., (_, largest)] = drawings;
    drawings
        .iter()
        .find(|(size, _)| f64::from(*size) >= wanted)
        .map_or(*largest, |&(_, bytes)| bytes)
}

/// Who operates this computer, as far as the background service is there to say it.
fn operator_row(model: &TrayModel) -> Option<&OperatorRow> {
    model
        .is_connected
        .then_some(model.operator.as_ref())
        .flatten()
}

/// Phone remote control's rows show while it is on and the background service is there.
fn remote_rows(model: &TrayModel) -> Option<&RemoteSummary> {
    model.is_connected.then(|| model.remote.summary()).flatten()
}

/// 「勿擾」 keeps this computer's notices away, and those of a background service on another
/// computer never come here (`is_remote`).
fn quiet_here(model: &TrayModel, is_remote: bool) -> Quiet {
    if model.is_connected && !is_remote {
        model.quiet
    } else {
        Quiet::NotOffered
    }
}

/// Under the accounts: the connection (or the phone asking to pair), a new phone signed in, a
/// phone using a conversation's terminal, and keeping awake. The first three open 「設定 › 手機」,
/// where a request opens on itself.
fn add_remote_rows<'m, R: Runtime>(
    app: &AppHandle<R>,
    mut menu: MenuBuilder<'m, R, AppHandle<R>>,
    summary: &RemoteSummary,
    phones_at_terminals: &[&str],
    language: Language,
) -> tauri::Result<MenuBuilder<'m, R, AppHandle<R>>> {
    let title = match &summary.asking {
        Some(name) => remote::asking_text(name, language),
        None => remote::status_text(summary, language),
    };
    menu = menu
        .item(&PredefinedMenuItem::separator(app)?)
        .item(&MenuItemBuilder::with_id(MenuCommand::OpenPhoneSettings.id(), title).build(app)?);
    if summary.has_new_phone {
        let notice = remote::new_phone_text(language);
        menu = menu
            .item(&MenuItemBuilder::with_id(MenuCommand::OpenPhoneNotice.id(), notice).build(app)?);
    }
    if let Some(using) = terminals::text(phones_at_terminals, language) {
        menu = menu.item(
            &MenuItemBuilder::with_id(MenuCommand::OpenPhoneTerminals.id(), using).build(app)?,
        );
    }
    if summary.is_keeping_awake {
        menu = menu.item(
            &MenuItemBuilder::new(remote::awake_text(language))
                .enabled(false)
                .build(app)?,
        );
    }
    Ok(menu)
}

fn build_menu<R: Runtime>(
    app: &AppHandle<R>,
    model: &TrayModel,
    unseen: Option<u32>,
    language: Language,
) -> tauri::Result<Menu<R>> {
    let text = |label: Label| label.text(language);
    let mut menu = MenuBuilder::new(app);
    if let Some(operator) = operator_row(model) {
        let who = session::menu_text(&operator.text(language));
        menu = menu
            .item(&MenuItemBuilder::new(who).enabled(false).build(app)?)
            .item(
                &MenuItemBuilder::with_id(
                    MenuCommand::EndSession.id(),
                    session::end_text(language),
                )
                .build(app)?,
            )
            .item(&PredefinedMenuItem::separator(app)?);
    }
    if !model.is_connected {
        menu = menu.item(
            &MenuItemBuilder::new(text(Label::Connecting))
                .enabled(false)
                .build(app)?,
        );
    } else if model.accounts.is_empty() {
        menu = menu.item(
            &MenuItemBuilder::new(text(Label::NoAccounts))
                .enabled(false)
                .build(app)?,
        );
    } else {
        for account in &model.accounts {
            menu = menu.item(&account_item(app, account, language)?);
        }
    }
    if let Some(count) = unseen {
        menu = menu.item(&PredefinedMenuItem::separator(app)?).item(
            &MenuItemBuilder::with_id(MenuCommand::OpenTeam.id(), unseen::text(count, language))
                .build(app)?,
        );
    }
    if let Some(summary) = remote_rows(model) {
        let phones = model.phone_terminals.names();
        menu = add_remote_rows(app, menu, summary, &phones, language)?;
    }
    menu = menu.item(&PredefinedMenuItem::separator(app)?).item(
        &MenuItemBuilder::with_id(MenuCommand::OpenApp.id(), text(Label::OpenApp)).build(app)?,
    );
    let is_remote = app
        .try_state::<DaemonLink>()
        .is_some_and(|link| link.is_remote());
    if let Some(row) = quiet::row(app, quiet_here(model, is_remote), language)? {
        menu = menu.item(&row);
    }
    menu.item(
        &MenuItemBuilder::with_id(MenuCommand::StopAll.id(), text(Label::StopAll))
            .enabled(model.is_connected && model.has_active_accounts())
            .build(app)?,
    )
    .item(&PredefinedMenuItem::separator(app)?)
    .item(&MenuItemBuilder::with_id(MenuCommand::Quit.id(), text(Label::Quit)).build(app)?)
    .build()
}

/// The state is spelled out: menus on current macOS show no item images, so no status dots.
fn account_item<R: Runtime>(
    app: &AppHandle<R>,
    account: &Account,
    language: Language,
) -> tauri::Result<MenuItem<R>> {
    let label = match account.state {
        AccountState::Running => Label::Running,
        AccountState::Starting => Label::Starting,
        AccountState::Stopping => Label::Stopping,
        AccountState::Failed => Label::Failed,
        AccountState::Stopped => Label::Stopped,
        AccountState::Moving => Label::Moving,
        AccountState::Deleting => Label::Deleting,
    };
    let title = format!("{} — {}", account.name, label.text(language));
    MenuItemBuilder::with_id(MenuCommand::OpenAccount(account.slot).id(), title)
        .enabled(account.state != AccountState::Deleting)
        .build(app)
}

fn tooltip(model: &TrayModel, language: Language) -> String {
    if let Some(operator) = operator_row(model) {
        return format!("Claude Manager · {}", operator.tooltip(language));
    }
    let running = model
        .accounts
        .iter()
        .filter(|account| account.state == AccountState::Running)
        .count();
    let accounts = match (language, running) {
        (_, 0) => "Claude Manager".to_owned(),
        (Language::En, 1) => "Claude Manager · 1 account running".to_owned(),
        (Language::En, count) => format!("Claude Manager · {count} accounts running"),
        (Language::ZhTw, count) => format!("Claude Manager · {count} 個帳號執行中"),
        (Language::ZhCn, count) => format!("Claude Manager · {count} 个账号运行中"),
        (Language::Ja, count) => format!("Claude Manager · {count} 個のアカウントが実行中"),
    };
    match remote_rows(model) {
        Some(summary) if !summary.in_use.is_empty() => {
            format!("{accounts} · {}", remote::in_use_text(language))
        }
        _ => accounts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_phone_rows_have_ids_of_their_own() {
        let status = MenuCommand::OpenPhoneSettings.id();
        let notice = MenuCommand::OpenPhoneNotice.id();
        let terminals = MenuCommand::OpenPhoneTerminals.id();
        assert_ne!(status, notice);
        assert!(terminals != status && terminals != notice);
        assert_eq!(
            MenuCommand::parse(&terminals),
            Some(MenuCommand::OpenPhoneTerminals)
        );
        assert_eq!(
            MenuCommand::parse(&status),
            Some(MenuCommand::OpenPhoneSettings)
        );
        assert_eq!(
            MenuCommand::parse(&notice),
            Some(MenuCommand::OpenPhoneNotice)
        );
    }

    fn pixels(bytes: &[u8]) -> (u32, u32) {
        let image = Image::from_bytes(bytes).expect("the tray images are PNG files");
        (image.width(), image.height())
    }

    #[test]
    fn menu_bar_drawings_are_for_retina_pixels() {
        assert_eq!(pixels(TEMPLATE_ICON), (36, 36));
        assert_eq!(pixels(OPERATED_ICON), (52, 36), "as high as the template");
    }

    #[test]
    fn each_windows_drawing_has_its_listed_size() {
        for (size, bytes) in WINDOWS_ICONS.into_iter().chain(OPERATED_WINDOWS_ICONS) {
            assert_eq!(pixels(bytes), (size, size));
        }
    }

    /// Orange on every ground: macOS would paint a template in the menu bar's own colour.
    #[test]
    fn the_drawing_while_someone_operates_this_computer_keeps_its_colour() {
        assert!(!Look::Operated.is_template() && Look::Dot.is_template());
        let drawings = OPERATED_WINDOWS_ICONS.map(|(_, bytes)| bytes);
        for bytes in drawings.into_iter().chain([OPERATED_ICON]) {
            let image = Image::from_bytes(bytes).unwrap();
            let pixels = image.rgba().as_chunks::<4>().0;
            let orange = pixels
                .iter()
                .filter(|pixel| **pixel == [0xc8, 0x44, 0, 0xff]);
            assert!(orange.count() * 2 > pixels.len());
        }
        assert_ne!(
            windows_icon(Look::Operated, 1.0),
            windows_icon(Look::Plain, 1.0)
        );
    }

    #[test]
    fn who_operates_this_computer_comes_before_everything_else() {
        let grant = crate::operated::tests::grant("a", cm_proto::PluginGrantState::Active);
        let mut model = TrayModel::new();
        model.operator = Some(OperatorRow::of(&grant));
        assert_eq!(operator_row(&model), None, "not while nobody can tell");
        assert_eq!(tooltip(&model, Language::ZhTw), "Claude Manager");
        model.is_connected = true;
        assert!(operator_row(&model).is_some());
        assert_eq!(
            tooltip(&model, Language::ZhTw),
            "Claude Manager · 正在接受「Mia Chen」的遠端服務"
        );
    }

    #[test]
    fn quiet_is_for_the_notices_of_a_service_that_is_there_and_here() {
        let mut model = TrayModel::new();
        model.quiet = Quiet::Off;
        assert_eq!(quiet_here(&model, false), Quiet::NotOffered);
        model.is_connected = true;
        assert_eq!(quiet_here(&model, false), Quiet::Off);
        assert_eq!(quiet_here(&model, true), Quiet::NotOffered);
        model.quiet = Quiet::NotOffered;
        assert_eq!(quiet_here(&model, false), Quiet::NotOffered);
    }

    #[test]
    fn windows_takes_the_drawing_for_the_display_scaling() {
        let picked = |scale| pixels(windows_icon(Look::Plain, scale)).0;
        assert_eq!(picked(1.0), 16);
        assert_eq!(picked(1.25), 20);
        assert_eq!(picked(1.5), 24);
        assert_eq!(picked(1.75), 32);
        assert_eq!(picked(2.0), 32);
        assert_eq!(picked(2.5), 40);
        assert_eq!(picked(3.0), 48);
        assert_eq!(picked(4.0), 48);
    }
}
