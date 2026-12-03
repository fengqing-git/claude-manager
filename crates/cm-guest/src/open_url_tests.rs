//! `assets/open-url` where Linux's browser is its own Google Chrome (the root marker), run with
//! `/bin/sh` against stand-ins for the marker, `cm-mcp` and the display program. Without the
//! marker nothing may change (the tests in `assets` cover that script as it was).

// Runs the guest script with /bin/sh; nothing to leak.
#![allow(clippy::disallowed_methods, clippy::unwrap_used)]

use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const OPEN_URL: &str = include_str!("../assets/open-url");

/// The script with its fixed paths moved into a scratch folder.
struct Guest {
    directory: tempfile::TempDir,
}

impl Guest {
    fn new(has_marker: bool) -> Self {
        // Short, for the Unix sockets inside.
        let directory = tempfile::Builder::new()
            .prefix("cm")
            .tempdir_in("/tmp")
            .unwrap();
        let guest = Self { directory };
        for name in ["bridge", "display"] {
            let said = guest.path(&format!("{name}.said"));
            let status = guest.path(&format!("{name}.status"));
            std::fs::write(
                guest.path(name),
                format!(
                    "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\n[ ! -f '{}' ]\n",
                    said.display(),
                    status.display()
                ),
            )
            .unwrap();
            std::fs::set_permissions(guest.path(name), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        if has_marker {
            std::fs::write(guest.path("marker"), "chrome\n").unwrap();
        }
        let content = OPEN_URL
            .replace(
                "/usr/local/libexec/cm/cm-desktop-display",
                guest.path("display").to_str().unwrap(),
            )
            .replace(
                "/usr/local/libexec/cm/cm-mcp",
                guest.path("bridge").to_str().unwrap(),
            )
            .replace("/etc/cm/browser", guest.path("marker").to_str().unwrap());
        std::fs::write(guest.path("open-url"), content).unwrap();
        guest
    }

    fn path(&self, name: &str) -> PathBuf {
        self.directory.path().join(name)
    }

    /// A display session's socket in a folder named like its launcher's.
    fn socket(&self, folder: &str) -> (PathBuf, UnixListener) {
        let folder = self.path(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join("open.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        (socket, listener)
    }

    fn open(&self, url: &str, socket: Option<&Path>, token: Option<&str>) -> Output {
        for name in ["bridge.said", "display.said"] {
            let _ = std::fs::remove_file(self.path(name));
        }
        let mut command = Command::new("/bin/sh");
        command
            .arg(self.path("open-url"))
            .arg(url)
            .env_remove("CM_OSC_TOKEN")
            .env_remove("CM_DESKTOP_SOCKET");
        if let Some(socket) = socket {
            command.env("CM_DESKTOP_SOCKET", socket);
        }
        if let Some(token) = token {
            command.env("CM_OSC_TOKEN", token);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{url}: {output:?}");
        output
    }

    fn said(&self, name: &str) -> Option<String> {
        std::fs::read_to_string(self.path(&format!("{name}.said"))).ok()
    }

    fn make_fail(&self, name: &str) {
        std::fs::write(self.path(&format!("{name}.status")), "").unwrap();
    }
}

fn printed(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn without_a_terminal_or_claude_desktop_the_app_hears_of_the_link() {
    let guest = Guest::new(true);
    for url in [
        "https://claude.ai/oauth/authorize?code=1&state=2",
        "http://localhost:5173/a b",
        "HTTPS://Example.com/",
    ] {
        let output = guest.open(url, None, None);
        assert_eq!(guest.said("bridge"), Some(format!("open-url\n{url}\n")));
        assert_eq!(printed(&output), "", "nothing printed instead");
    }
    guest.make_fail("bridge");
    let output = guest.open("https://example.com/", None, None);
    assert_eq!(
        printed(&output),
        "Open this link in a browser: https://example.com/\n"
    );
}

#[test]
fn claude_links_go_to_the_app_before_any_terminal_or_socket() {
    let guest = Guest::new(true);
    let (socket, _listener) = guest.socket("cm-desktop.abc");
    let url = "claude://login/google-auth?code=1";
    let output = guest.open(url, Some(&socket), Some("token"));
    assert_eq!(guest.said("bridge"), Some(format!("open-url\n{url}\n")));
    assert_eq!(guest.said("display"), None);
    assert!(output.stdout.is_empty() && output.stderr.is_empty());

    guest.make_fail("bridge");
    let output = guest.open(url, Some(&socket), Some("token"));
    assert_eq!(guest.said("display"), None, "it could not open this either");
    assert_eq!(
        printed(&output),
        format!("Open this link in a browser: {url}\n")
    );
}

#[test]
fn claude_desktops_own_session_keeps_its_socket() {
    let guest = Guest::new(true);
    let (claude, _claude) = guest.socket("cm-desktop.abc");
    let (chrome, _chrome) = guest.socket("cm-chrome.abc");
    let url = "https://example.com/page";
    guest.open(url, Some(&claude), None);
    assert_eq!(guest.said("display"), Some(format!("open-url\n{url}\n")));
    assert_eq!(guest.said("bridge"), None);

    // Google Chrome's session is not Claude Desktop's for web links ...
    guest.open(url, Some(&chrome), None);
    assert_eq!(guest.said("bridge"), Some(format!("open-url\n{url}\n")));
    assert_eq!(guest.said("display"), None);
    // ... but still shows shared files.
    guest.open("/home/u/Downloads/a.pdf", Some(&chrome), None);
    assert_eq!(
        guest.said("display"),
        Some("open-url\n/home/u/Downloads/a.pdf\n".into())
    );
    assert_eq!(guest.said("bridge"), None);
}

#[test]
fn anything_but_web_pages_and_claude_links_is_only_printed() {
    let guest = Guest::new(true);
    for url in [
        "file:///etc/passwd",
        "mailto:a@example.com",
        "/tmp/report.html",
    ] {
        let output = guest.open(url, None, None);
        assert_eq!(guest.said("bridge"), None, "{url}");
        assert_eq!(
            printed(&output),
            format!("Open this link in a browser: {url}\n")
        );
    }
}

#[test]
fn without_the_marker_the_app_is_never_asked() {
    let guest = Guest::new(false);
    let (claude, _claude) = guest.socket("cm-desktop.abc");
    let (chrome, _chrome) = guest.socket("cm-chrome.abc");
    for url in ["https://example.com/", "claude://login"] {
        let output = guest.open(url, None, None);
        assert_eq!(guest.said("bridge"), None, "{url}");
        assert_eq!(
            printed(&output),
            format!("Open this link in a browser: {url}\n")
        );
        for socket in [&claude, &chrome] {
            guest.open(url, Some(socket), None);
            assert_eq!(guest.said("display"), Some(format!("open-url\n{url}\n")));
            assert_eq!(guest.said("bridge"), None, "{url}");
        }
    }
}
