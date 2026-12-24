//! The session's app itself (see `app_spec`): its environment, its launches and its process
//! group.

use std::ffi::OsString;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{OnceLock, mpsc};
use std::time::Instant;

use crate::app_spec::AppKind;
use crate::args::Buttons;
use crate::chrome_pages::ChromePages;
use crate::linux::reaper;

/// Per launch; the rest of the app's output is dropped.
const MAX_LOG_BYTES: usize = 4 << 20;
pub(crate) const DESKTOP_NAME: &str = "ClaudeManager";
const BUTTON_SCHEMA: &str = "org.gnome.desktop.wm.preferences";
const BUTTON_KEY: &str = "button-layout";
const INTERFACE_SCHEMA: &str = "org.gnome.desktop.interface";
const COLOR_SCHEME_KEY: &str = "color-scheme";

pub(crate) struct App {
    pub kind: AppKind,
    /// Who draws the buttons of its windows.
    pub buttons: Buttons,
    env: Vec<(OsString, OsString)>,
    log: Option<PathBuf>,
    /// The app's executable, links resolved (`/usr/lib/claude-desktop/claude-desktop`,
    /// `/opt/google/chrome/chrome`).
    pub program: Option<PathBuf>,
    /// The first main process: its exit says whether the app quit (or restarts itself).
    pub first: Option<i32>,
    /// Google Chrome's pages and starts; unused for Claude Desktop.
    pub pages: ChromePages,
}

impl App {
    pub fn new(kind: AppKind, buttons: Buttons, env: Vec<(OsString, OsString)>) -> Self {
        let spec = kind.spec();
        Self {
            kind,
            buttons,
            env,
            log: log_path(spec.log_name),
            program: match spec.program {
                Some(program) => Some(PathBuf::from(program)),
                None => program_path(spec.command),
            },
            first: None,
            pages: ChromePages::default(),
        }
    }

    fn command(&self) -> Command {
        let spec = self.kind.spec();
        let mut command = Command::new(spec.command);
        command
            .args(spec.args)
            .envs(self.env.iter().map(|(key, value)| (key, value)))
            .stdin(Stdio::null());
        match self.log.as_deref().and_then(capped_log) {
            Some((out, err)) => {
                command.stdout(out).stderr(err);
            }
            None => {
                command.stdout(Stdio::null()).stderr(Stdio::null());
            }
        }
        // A group of its own, so a terminal-style signal to the session never reaches it;
        // the session stops it (and whatever it restarted) through `reaper`.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
        command
    }

    /// Starts the app. Children are collected by `reaper` on this thread, not waited for:
    /// processes the app leaves behind become this process's children too.
    pub fn launch(&mut self) -> std::io::Result<()> {
        if let Some(path) = &self.log {
            let _ = File::create(path);
        }
        self.start(Vec::new())
    }

    /// Starts the app as the process whose exit counts; Google Chrome gets the pages that
    /// were waiting, then `urls`, on its command line.
    pub fn start(&mut self, urls: Vec<String>) -> std::io::Result<()> {
        let mut pages = match self.kind {
            AppKind::Claude => Vec::new(),
            AppKind::Chrome => self.pages.started(Instant::now()),
        };
        pages.extend(urls);
        let child = self.command().args(pages).spawn()?;
        self.first = i32::try_from(child.id()).ok();
        Ok(())
    }

    /// Whether a main process of the app is there.
    pub fn is_running(&self) -> bool {
        self.first.is_some()
            || self
                .program
                .as_deref()
                .is_some_and(|program| !reaper::main_processes(program).is_empty())
    }

    /// Runs the app again: Electron hands over to a running instance, which shows its
    /// window, or starts afresh when none runs.
    pub fn relaunch(&self) {
        self.hand_over(&[]);
    }

    /// A second launch beside the running app; Google Chrome opens each of `urls` in a tab of
    /// the running one, and a window when given none. Links are never logged.
    pub fn hand_over(&self, urls: &[String]) {
        if let Err(error) = self.command().args(urls).spawn() {
            eprintln!("cm-desktop-display: could not start the app again: {error}");
        }
    }

    /// Hands a `claude://` link to the app as its link handler would (`claude-desktop %U`):
    /// a second launch that passes it to the running instance. The link is never logged.
    pub fn open_uri(&self, url: &str) {
        if self.kind != AppKind::Claude || !cm_desktop_wire::is_claude_link(url) {
            return;
        }
        let mut command = self.command();
        command.arg(url);
        if let Err(error) = command.spawn() {
            eprintln!("cm-desktop-display: could not hand the app a link: {error}");
        }
    }
}

/// The app's stdout and stderr, both into one pipe whose first `MAX_LOG_BYTES` go to the
/// log; the rest is read and dropped so the app never blocks on it.
fn capped_log(path: &Path) -> Option<(Stdio, Stdio)> {
    let mut file = File::options().create(true).append(true).open(path).ok()?;
    let (reader, writer) = rustix::pipe::pipe_with(rustix::pipe::PipeFlags::CLOEXEC).ok()?;
    let second = writer.try_clone().ok()?;
    std::thread::Builder::new()
        .name("app-log".into())
        .spawn(move || {
            let mut reader = File::from(reader);
            let mut buffer = [0u8; 16 << 10];
            let mut written = 0;
            while let Ok(count) = reader.read(&mut buffer) {
                if count == 0 {
                    break;
                }
                if written < MAX_LOG_BYTES {
                    let keep = count.min(MAX_LOG_BYTES - written);
                    let _ = file.write_all(&buffer[..keep]);
                    written += keep;
                }
            }
        })
        .ok()?;
    Some((Stdio::from(writer), Stdio::from(second)))
}

/// Where `command` resolves on the search path.
fn program_path(command: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(command))
        .find(|candidate| candidate.is_file())
        .and_then(|candidate| candidate.canonicalize().ok())
}

/// The app's own output stays in Linux, overwritten by each session.
fn log_path(name: &str) -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    let folder = Path::new(&home).join(".cache/cm-desktop");
    std::fs::create_dir_all(&folder).ok()?;
    Some(folder.join(name))
}

/// `CLAUDE_CODE_PLUGIN_DIRS` and `CLAUDE_CODE_SHELL_PREFIX` for the Code tab, each only when
/// it passes its checks: the plugin folder is this user's and nobody else may write it; the
/// shell prefix is root's, executable, and nobody else may write it.
pub(crate) fn code_tab_env(
    plugin_dir: Option<&Path>,
    shell_prefix: Option<&Path>,
) -> Vec<(OsString, OsString)> {
    use std::os::unix::fs::MetadataExt;
    let me = rustix::process::getuid().as_raw();
    let mut env = Vec::new();
    if let Some(dir) = plugin_dir {
        let is_ours = std::fs::symlink_metadata(dir)
            .is_ok_and(|meta| meta.is_dir() && meta.uid() == me && meta.mode() & 0o022 == 0);
        if is_ours {
            env.push(("CLAUDE_CODE_PLUGIN_DIRS".into(), dir.as_os_str().to_owned()));
        } else {
            eprintln!("cm-desktop-display: ignoring a plugin folder that is not this user's own");
        }
    }
    if let Some(prefix) = shell_prefix {
        let is_trusted = std::fs::symlink_metadata(prefix).is_ok_and(|meta| {
            meta.is_file()
                && meta.uid() == 0
                && meta.mode() & 0o022 == 0
                && meta.mode() & 0o111 != 0
        });
        if is_trusted {
            env.push((
                "CLAUDE_CODE_SHELL_PREFIX".into(),
                prefix.as_os_str().to_owned(),
            ));
        } else {
            eprintln!(
                "cm-desktop-display: ignoring a shell prefix that is not a root-owned program"
            );
        }
    }
    env
}

/// The environment the app and D-Bus-started helpers (the file chooser portal) share.
pub(crate) fn session_env(dir: &Path, socket: &Path) -> Vec<(OsString, OsString)> {
    let mut env: Vec<(OsString, OsString)> = vec![
        ("WAYLAND_DISPLAY".into(), socket.as_os_str().to_owned()),
        ("XDG_SESSION_TYPE".into(), "wayland".into()),
        ("XDG_CURRENT_DESKTOP".into(), DESKTOP_NAME.into()),
        (
            "CM_DESKTOP_SOCKET".into(),
            dir.join("open.sock").into_os_string(),
        ),
        ("NO_AT_BRIDGE".into(), "1".into()),
    ];
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        env.push(("XDG_RUNTIME_DIR".into(), runtime));
    }
    env
}

/// Where the app finds its speaker (`linux::sound`).
pub(crate) fn sound_env(socket: &Path) -> (OsString, OsString) {
    let mut server = OsString::from("unix:");
    server.push(socket);
    ("PULSE_SERVER".into(), server)
}

/// Claude Desktop draws the window buttons GTK's decoration layout names. Under Wayland GTK
/// takes it from GSettings (a `settings.ini` loses to the schema default `appmenu:close`), so
/// the account's own setting is set to what this computer needs.
pub(crate) fn set_button_layout(buttons: Buttons) {
    let layout = match buttons {
        Buttons::Hidden => ":",
        Buttons::Default => ":minimize,maximize,close",
    };
    set_setting(
        BUTTON_SCHEMA,
        BUTTON_KEY,
        layout,
        "the window button layout",
    );
}

/// Light or dark, as this computer shows apps. Claude Desktop follows it as it starts and while
/// it runs (the settings portal's `color-scheme`, which xdg-desktop-portal-gtk takes from here).
pub(crate) fn set_color_scheme(dark: bool) {
    let scheme = if dark { "prefer-dark" } else { "default" };
    set_setting(
        INTERFACE_SCHEMA,
        COLOR_SCHEME_KEY,
        scheme,
        "the light or dark appearance",
    );
}

/// The same, off the Wayland loop (`gsettings` waits on the session bus). One worker applies
/// the switches in order and skips to the newest, so a quick dark-then-light never ends dark.
pub(crate) fn set_color_scheme_soon(dark: bool) {
    static WORKER: OnceLock<Option<mpsc::Sender<bool>>> = OnceLock::new();
    let worker = WORKER.get_or_init(|| {
        let (sender, switches) = mpsc::channel::<bool>();
        std::thread::Builder::new()
            .name("color-scheme".into())
            .spawn(move || {
                while let Ok(mut dark) = switches.recv() {
                    while let Ok(newer) = switches.try_recv() {
                        dark = newer;
                    }
                    set_color_scheme(dark);
                }
            })
            .ok()
            .map(|_| sender)
    });
    if !worker
        .as_ref()
        .is_some_and(|sender| sender.send(dark).is_ok())
    {
        eprintln!("cm-desktop-display: could not follow the light or dark appearance");
    }
}

/// Sets one of the account's GSettings keys, unless it already holds `value`.
fn set_setting(schema: &str, key: &str, value: &str, what: &str) {
    let current = Command::new("gsettings")
        .args(["get", schema, key])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let wanted = format!("'{value}'");
    if current.is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == wanted) {
        return;
    }
    let status = Command::new("gsettings")
        .args(["set", schema, key, value])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !status.is_ok_and(|status| status.success()) {
        eprintln!("cm-desktop-display: could not set {what}");
    }
}

/// Lets D-Bus-activated services (the portals) find this display.
pub(crate) fn update_activation_environment(env: &[(OsString, OsString)]) {
    let names: Vec<&OsString> = env.iter().map(|(name, _)| name).collect();
    let status = Command::new("dbus-update-activation-environment")
        .args(names)
        .envs(env.iter().map(|(key, value)| (key, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if !status.is_ok_and(|status| status.success()) {
        eprintln!("cm-desktop-display: could not update the D-Bus activation environment");
    }
}

/// The installed app's version, as its package reports it.
pub(crate) fn app_version(kind: AppKind) -> Option<String> {
    let output = Command::new("dpkg-query")
        .args(["-W", "-f=${Version}", kind.spec().package])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let version = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (!version.is_empty() && version.len() <= 128).then_some(version)
}
