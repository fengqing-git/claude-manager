//! "Show in file manager" (Electron's `shell.showItemInFolder`) shows shared files in this
//! computer's file manager: the display program owns `org.freedesktop.FileManager1` on the
//! session's bus. Called straight with `gdbus`, through the portal's `OpenURI.OpenDirectory`
//! (python3-dbus, which can pass a file descriptor), and from the app's own menu
//! (Help → Troubleshooting → Show Logs in File Manager: the app zips its logs into its
//! Downloads folder and shows the zip; [`point_downloads`] puts that folder in a shared one).

use std::path::Path;
use std::time::Duration;

use anyhow::bail;
use cm_desktop_wire::{Role, ToGuest, ToHost, VERSION, WindowId};
use cm_instance::InstanceRuntime;
use url::Url;

use crate::desktop::checks::{SCALE, SCREEN, finish_failed};
use crate::desktop::host::Host;
use crate::desktop::{menus, prepare};
use crate::env::Env;
use crate::guest;

const NAME: &str = "org.freedesktop.FileManager1";
const PATH: &str = "/org/freedesktop/FileManager1";
/// Where the test leaves its D-Bus monitor and scripts inside Linux.
const WORK: &str = "/tmp/cm-reveal-e2e";
/// "Show Logs in File Manager", the first row of Help → Troubleshooting.
const SHOW_LOGS_ROW: f64 = 27.0;
/// The app writes diagnostics and zips its logs before it shows the zip.
const SHOW_LOGS_LIMIT: Duration = Duration::from_secs(90);
/// Where Linux's Downloads folder points while a session runs, in the shared `desktop/files`.
const DOWNLOADS: &str = "desktop/files/downloads";

/// The portal call an app makes: `OpenDirectory` with a descriptor of the file.
const OPEN_DIRECTORY: &str = r#"import dbus, os, sys
bus = dbus.SessionBus()
portal = bus.get_object("org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop")
fd = os.open(sys.argv[1], os.O_RDONLY | os.O_CLOEXEC)
print(portal.OpenDirectory("", dbus.types.UnixFd(fd), dbus.Dictionary({}, signature="sv"),
    dbus_interface="org.freedesktop.portal.OpenURI"))
"#;

/// `e2e desktop-reveal`: these checks alone, in a session of their own.
pub async fn desktop_reveal(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    prepare::install(env, runtime).await?;
    let secret = prepare::keyring_secret(env)?;
    point_downloads(env, runtime).await?;
    let mut host = Host::open(runtime, "hidden", &secret, &[]).await?;
    host.send(&ToGuest::Hello {
        version: VERSION,
        scale: SCALE,
        output_width: SCREEN.0,
        output_height: SCREEN.1,
        dark: false,
        frames_in_flight: cm_desktop_wire::MAX_FRAMES_IN_FLIGHT,
        scale_120: None,
        work_area: None,
        sound: false,
    })
    .await?;
    host.pump_until(Duration::from_secs(120), |host| host.toplevel().is_some())
        .await;
    let Some(id) = host.toplevel() else {
        finish_failed(env, &host, "desktop reveal: the main window shows");
        return Ok(());
    };
    host.settle(Duration::from_secs(3), Duration::from_secs(60))
        .await;
    let result = reveal(env, runtime, &mut host, id).await;
    host.eof().await?;
    host.pump_until(Duration::from_secs(20), |host| host.exit.is_some())
        .await;
    let _ = std::fs::write(env.path("desktop/display-stderr-reveal.txt"), &host.stderr);
    result
}

/// Linux's Downloads folder (`XDG_DOWNLOAD_DIR`) in a shared folder, before the app starts:
/// Electron reads it once. Without `user-dirs.dirs` it is the home folder.
pub async fn point_downloads(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let downloads = env.path(DOWNLOADS);
    std::fs::create_dir_all(&downloads)?;
    let line = format!(
        "XDG_DOWNLOAD_DIR=\"{}\"",
        downloads.canonicalize()?.to_string_lossy()
    );
    let ran = guest::sh(
        runtime,
        &format!(
            "mkdir -p ~/.config && printf '%s\\n' {} > ~/.config/user-dirs.dirs && rm -f ~/Claude-logs-*.zip",
            cm_guest::quote(&line)
        ),
    )
    .await?;
    if ran.status != cm_instance::ExitStatus::Code(0) {
        bail!("pointing Downloads failed: {}", ran.stderr.trim());
    }
    Ok(())
}

pub async fn reveal(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    id: WindowId,
) -> anyhow::Result<()> {
    // Let earlier opens' rate window pass first.
    host.pump_for(Duration::from_secs(11)).await;
    let bus = bus_export(runtime).await?;
    let files = env.path("desktop/files").canonicalize()?;
    let file = files.join("報告 1.txt");
    std::fs::write(&file, "shown in the file manager\n")?;
    let stderr_since = host.stderr.len();
    direct(env, runtime, host, &bus, &files, &file).await?;
    portal(env, runtime, host, &bus, &file).await?;
    menu(env, runtime, host, id, &bus).await?;
    let lines = host.traces_since(stderr_since);
    let folder = files.to_string_lossy();
    let leaks: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains(folder.as_ref()) || line.contains("報告"))
        .collect();
    let about: Vec<&String> = lines
        .iter()
        .filter(|line| line.contains("file manager") || line.contains("shared file"))
        .collect();
    env.report.check(
        "desktop reveal: the display program logs no paths",
        leaks.is_empty(),
        format!("{} lines about the file manager: {about:?}", about.len()),
    );
    let _ = std::fs::remove_file(&file);
    Ok(())
}

/// `ShowItems`, `ShowFolders` and refused calls, straight at the display program.
async fn direct(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &str,
    files: &Path,
    file: &Path,
) -> anyhow::Result<()> {
    let call = |method: &str, uris: &[String]| {
        let list = uris
            .iter()
            .map(|uri| format!("'{uri}'"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "gdbus call --session --timeout 10 --dest {NAME} --object-path {PATH} --method {NAME}.{method} {} ''; echo rc=$?",
            cm_guest::quote(&format!("[{list}]"))
        )
    };
    let file_uri = uri(file)?;
    let shared_txt = files.join("shared.txt");
    let many: Vec<String> = (0..9).map(|_| uri(&shared_txt)).collect::<Result<_, _>>()?;
    let script = [
        bus.to_owned(),
        format!(
            "gdbus call --session --dest org.freedesktop.DBus --object-path /org/freedesktop/DBus --method org.freedesktop.DBus.NameHasOwner {NAME}"
        ),
        call("ShowItems", std::slice::from_ref(&file_uri)),
        call("ShowFolders", &[uri(files)?]),
        call("ShowItems", &["file:///etc/hostname".to_owned()]),
        call("ShowItems", &[shared_txt.to_string_lossy().into_owned()]),
        call("ShowItemProperties", &many),
    ]
    .join("\n");
    let since = host.messages.len();
    let windows = toplevels(host);
    let ran = guest::sh(runtime, &script).await?;
    host.pump_for(Duration::from_secs(2)).await;
    let shown = opened(host, since);
    let codes: Vec<&str> = ran
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("rc="))
        .collect();
    let owner = ran.stdout.lines().next().unwrap_or_default().trim();
    let expected = vec![
        (file.to_string_lossy().into_owned(), true),
        (files.to_string_lossy().into_owned(), true),
    ];
    env.report.check(
        "desktop reveal: the display program owns FileManager1; ShowItems and ShowFolders show shared items, others are refused",
        owner == "(true,)"
            && shown == expected
            && codes == ["0"; 5]
            && toplevels(host) == windows,
        format!(
            "owner {owner:?}; open_path messages {shown:?}; gdbus exit codes {codes:?}; stderr {:?}; new toplevels {:?}",
            ran.stderr.trim(),
            new_toplevels(host, &windows)
        ),
    );
    Ok(())
}

/// What Electron does while the portal runs: `OpenURI.OpenDirectory` with the file's
/// descriptor; the portal calls `ShowItems`.
async fn portal(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    bus: &str,
    file: &Path,
) -> anyhow::Result<()> {
    let script = format!(
        "{bus}\nmkdir -p {WORK} && cat > {WORK}/open-directory.py <<'CM_E2E_END'\n{OPEN_DIRECTORY}CM_E2E_END\npython3 -I {WORK}/open-directory.py {}; echo rc=$?",
        cm_guest::quote(&file.to_string_lossy())
    );
    let since = host.messages.len();
    let windows = toplevels(host);
    let ran = guest::sh(runtime, &script).await?;
    host.pump_until(Duration::from_secs(10), |host| {
        !opened(host, since).is_empty()
    })
    .await;
    host.pump_for(Duration::from_secs(2)).await;
    let shown = opened(host, since);
    env.report.check(
        "desktop reveal: the portal's OpenDirectory shows the file on this computer, no Linux app",
        shown == [(file.to_string_lossy().into_owned(), true)] && toplevels(host) == windows,
        format!(
            "open_path messages {shown:?}; portal answered {:?} {:?}; new toplevels {:?}",
            ran.stdout.trim(),
            ran.stderr.trim(),
            new_toplevels(host, &windows)
        ),
    );
    Ok(())
}

/// Help → Troubleshooting → Show Logs in File Manager: the app zips its logs into Downloads
/// and calls `shell.showItemInFolder` on the zip.
async fn menu(
    env: &mut Env,
    runtime: &InstanceRuntime,
    host: &mut Host,
    id: WindowId,
    bus: &str,
) -> anyhow::Result<()> {
    let downloads = env.path(DOWNLOADS).canonicalize()?;
    guest::sh(
        runtime,
        &format!(
            "{bus}
mkdir -p {WORK}
setsid sh -c 'exec timeout 150 dbus-monitor --session \"interface={NAME}\" \"interface=org.freedesktop.portal.OpenURI\" \"interface=org.freedesktop.impl.portal.AppChooser\" \"type=error\"' </dev/null >{WORK}/monitor.txt 2>&1 &
echo $! > {WORK}/monitor.pid
sleep 1"
        ),
    )
    .await?;
    let since = host.messages.len();
    let windows = toplevels(host);
    let is_clicked = click_show_logs(host, id).await?;
    let zip = |host: &Host| {
        opened(host, since)
            .into_iter()
            .find(|(path, reveal)| *reveal && path.ends_with(".zip"))
    };
    host.pump_until(SHOW_LOGS_LIMIT, |host| zip(host).is_some())
        .await;
    host.pump_for(Duration::from_secs(2)).await;
    let shown = opened(host, since);
    let new = new_toplevels(host, &windows);
    if let Some(window) = new.first() {
        let _ = host.save_png(*window, &env.path("desktop/24-reveal-linux-window.png"));
    }
    let monitored = guest::sh(
        runtime,
        &format!(
            "kill $(cat {WORK}/monitor.pid) 2>/dev/null
rm -f ~/.config/user-dirs.dirs
sleep 0.5; grep -E 'member=(ShowItems|ShowFolders|OpenDirectory|ChooseApplication)|^error' {WORK}/monitor.txt | sed -E -e 's/.*interface=([^;]*); member=([A-Za-z]*).*/\\1.\\2/' -e 's/^error .*error_name=([^ ]*).*/  error \\1/' | uniq"
        ),
    )
    .await?;
    let zip = zip(host);
    let is_shared_zip = zip
        .as_ref()
        .is_some_and(|(path, _)| Path::new(path).starts_with(&downloads));
    if let Some((path, _)) = zip.as_ref().filter(|_| is_shared_zip) {
        let _ = std::fs::remove_file(path);
    }
    let calls: Vec<&str> = monitored.stdout.lines().collect();
    env.report.check(
        "desktop reveal: Show Logs in File Manager shows the logs on this computer, no Linux app",
        is_clicked && is_shared_zip && new.is_empty(),
        format!(
            "menu clicked: {is_clicked}; open_path messages {:?}; D-Bus calls {calls:?}; new toplevels {new:?}",
            shown
                .iter()
                .map(|(path, reveal)| (
                    Path::new(path)
                        .strip_prefix(&downloads)
                        .map_or_else(|_| path.clone(), |name| format!("<downloads>/{}", name.display())),
                    *reveal
                ))
                .collect::<Vec<_>>()
        ),
    );
    Ok(())
}

async fn click_show_logs(host: &mut Host, id: WindowId) -> anyhow::Result<bool> {
    let Some(menu) = menus::open(host, id, menus::MENU_BUTTON.0, menus::MENU_BUTTON.1, &[]).await?
    else {
        return Ok(false);
    };
    let Some(help) = menus::open(host, menu, 50.0, menus::HELP_ROW, &[menu]).await? else {
        menus::close_popups(host).await?;
        return Ok(false);
    };
    let Some(troubleshooting) =
        menus::open(host, help, 70.0, menus::TROUBLESHOOTING_ROW, &[menu, help]).await?
    else {
        menus::close_popups(host).await?;
        return Ok(false);
    };
    host.settle(Duration::from_millis(500), Duration::from_secs(5))
        .await;
    menus::open(
        host,
        troubleshooting,
        100.0,
        SHOW_LOGS_ROW,
        &[menu, help, troubleshooting],
    )
    .await?;
    Ok(true)
}

/// `export DBUS_SESSION_BUS_ADDRESS=…` of the running display program's session bus.
async fn bus_export(runtime: &InstanceRuntime) -> anyhow::Result<String> {
    let ran = guest::sh(
        runtime,
        "pid=$(pgrep -o -x cm-desktop-disp) && tr '\\0' '\\n' < /proc/$pid/environ | sed -n 's/^DBUS_SESSION_BUS_ADDRESS=//p'",
    )
    .await?;
    let address = ran.stdout.trim();
    if address.is_empty() {
        bail!("no session bus address: {}", ran.stderr.trim());
    }
    Ok(format!(
        "export DBUS_SESSION_BUS_ADDRESS={}",
        cm_guest::quote(address)
    ))
}

fn uri(path: &Path) -> anyhow::Result<String> {
    Url::from_file_path(path)
        .map(String::from)
        .map_err(|()| anyhow::anyhow!("{} is not absolute", path.display()))
}

/// `open_path` messages since `since`: path and whether to show it.
fn opened(host: &Host, since: usize) -> Vec<(String, bool)> {
    host.messages_since(since)
        .iter()
        .filter_map(|message| match message {
            ToHost::OpenPath { path, reveal } => Some((path.clone(), *reveal)),
            _ => None,
        })
        .collect()
}

fn toplevels(host: &Host) -> Vec<WindowId> {
    host.windows
        .iter()
        .filter(|(_, window)| window.role == Role::Toplevel)
        .map(|(id, _)| *id)
        .collect()
}

fn new_toplevels(host: &Host, before: &[WindowId]) -> Vec<WindowId> {
    toplevels(host)
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect()
}
