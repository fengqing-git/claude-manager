//! What a linked window keeps its daemon from doing on this computer, beyond the commands its
//! page does not have: addresses open only once the person agreed to them, the clipboard
//! changes hands only when they copy or paste, and no path the daemon names is one of this
//! computer's.

use std::time::Duration;

use cm_proto::ApiError;
use tauri::{AppHandle, Manager, Url, Window};
use tauri_plugin_dialog::{DialogExt as _, MessageDialogButtons};
use tokio::sync::oneshot;
use url::{Host, Position};

use super::commands::WindowInfo;
use super::text;
use crate::commands::host;
use crate::{focus, native, window};

/// How much of an address a dialog shows: a longer one could push its buttons off the screen.
const MAX_SHOWN_CHARS: usize = 500;
/// How much of a host name with its port: enough for any that people know.
const MAX_SHOWN_HOST_CHARS: usize = 64;
/// The longest name DNS has.
const MAX_HOST_CHARS: usize = 253;
/// How long after the person last used this computer a copy can still be theirs.
const COPY_WINDOW: Duration = Duration::from_secs(10);

/// Whether this program is a linked window.
pub(crate) fn is_guarded() -> bool {
    cm_platform::is_linked_window()
}

/// Whose computer a linked window shows, to stand between quotation marks; `None` in Claude
/// Manager itself.
pub(crate) fn whose(app: &AppHandle) -> Option<String> {
    app.try_state::<WindowInfo>()
        .map(|info| info.banner_label.clone())
}

/// `title` for a window of the other computer's, such as one of its Claude Desktop: whose it is
/// comes first, so it is never taken for one of this computer's.
pub(crate) fn mark_title(app: &AppHandle, title: &str) -> String {
    match whose(app) {
        Some(whose) if title.is_empty() => whose,
        Some(whose) => format!("{whose} – {title}"),
        None => title.to_owned(),
    }
}

/// Opens `url` in the browser when the person says so, shown where it leads: the page may have
/// shown something else. One that stands for the computer it is opened on never opens.
pub(super) async fn open_external(app: &AppHandle, url: &str) -> Result<(), ApiError> {
    let url = address(url)?;
    let Some(info) = app.try_state::<WindowInfo>() else {
        return Err(ApiError::internal("not a linked window"));
    };
    let language = app.state::<native::NativeState>().language();
    let whose = info.banner_label.as_str();
    if is_own_address(&url) {
        let words = text::own_address(language, whose, &shown(&url));
        let close = MessageDialogButtons::OkCustom(words.close.to_owned());
        ask(app, words.title, words.message, close).await;
        return Ok(());
    }
    let words = text::open_address(language, whose, &shown_host(&url), &shown(&url));
    let buttons =
        MessageDialogButtons::OkCancelCustom(words.open.to_owned(), words.cancel.to_owned());
    if ask(app, words.title, words.message, buttons).await {
        host::open_external(app.clone(), url.into())
    } else {
        Ok(())
    }
}

/// Refuses to copy anything into this computer's clipboard unless it can be the person's doing:
/// `window` is in front, and they used the computer just now. The page itself asks for more, a
/// press or key of theirs that led to it.
pub(super) fn check_copy(window: &Window) -> Result<(), ApiError> {
    if may_copy(focus::has_focus(window), cm_platform::since_last_input()) {
        return Ok(());
    }
    Err(ApiError::invalid_request(
        "only the person using a linked window copies from it",
    ))
}

/// `since_input` is `None` where the system does not count it.
fn may_copy(is_focused: bool, since_input: Option<Duration>) -> bool {
    is_focused && since_input.is_none_or(|since| since <= COPY_WINDOW)
}

/// A web address, on a host that can exist: no dialog asks about one whose name is made so long
/// that nobody sees where it ends.
fn address(text: &str) -> Result<Url, ApiError> {
    let url = host::web_url(text)?;
    if url
        .host_str()
        .is_some_and(|name| name.chars().count() > MAX_HOST_CHARS)
    {
        return Err(ApiError::invalid_request("the host name is too long"));
    }
    Ok(url)
}

/// The host `url` leads to and its port, without the name and password some write before them to
/// look like another host. Of a long one the end, which is what tells whose it is.
fn shown_host(url: &Url) -> String {
    let host = &url[Position::BeforeHost..Position::AfterPort];
    let extra = host.chars().count().saturating_sub(MAX_SHOWN_HOST_CHARS);
    if extra == 0 {
        return host.to_owned();
    }
    let end: String = host.chars().skip(extra + 1).collect();
    format!("…{end}")
}

/// `url` as a dialog shows it: the start of a long one, which is what tells where it leads.
fn shown(url: &Url) -> String {
    let text = url.as_str();
    match text.char_indices().nth(MAX_SHOWN_CHARS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Whether `url` means a different computer wherever it is opened: the one that opens it.
fn is_own_address(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(Host::Ipv4(address)) => address.is_loopback() || address.is_unspecified(),
        Some(Host::Ipv6(address)) => {
            let mapped = address.to_ipv4_mapped();
            address.is_loopback()
                || address.is_unspecified()
                || mapped.is_some_and(|address| address.is_loopback() || address.is_unspecified())
        }
        None => false,
    }
}

/// Shows a system dialog over the window; whether the person agreed.
async fn ask(app: &AppHandle, title: &str, message: String, buttons: MessageDialogButtons) -> bool {
    let mut dialog = app.dialog().message(message).title(title).buttons(buttons);
    if let Some(main) = window::main_window(app) {
        dialog = dialog.parent(&main);
    }
    let (answer, answered) = oneshot::channel();
    dialog.show(move |is_agreed| {
        let _ = answer.send(is_agreed);
    });
    answered.await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_addresses_of_whichever_computer_opens_them() {
        for own in [
            "http://localhost:3000/",
            "https://LOCALHOST./login",
            "http://app.localhost/",
            "http://127.0.0.1:8080/?x=1",
            "http://127.8.9.1/",
            "http://0x7f000001/",
            "http://0.0.0.0:80/",
            "http://[::1]:5173/",
            "http://[::]/",
            "http://[::ffff:127.0.0.1]/",
        ] {
            assert!(is_own_address(&Url::parse(own).unwrap()), "{own}");
        }
        for other in [
            "https://example.com/localhost",
            "https://localhost.example.com/",
            "https://notlocalhost/",
            "http://192.168.1.20:3000/",
            "http://[2001:db8::1]/",
        ] {
            assert!(!is_own_address(&Url::parse(other).unwrap()), "{other}");
        }
    }

    #[test]
    fn says_where_an_address_really_leads() {
        for (url, host) in [
            ("https://example.com/a?b#c", "example.com"),
            (
                "https://claude.ai:443@elsewhere.example:8443/login",
                "elsewhere.example:8443",
            ),
            ("http://[2001:db8::1]:80/", "[2001:db8::1]"),
            ("https://例え.jp/", "xn--r8jz45g.jp"),
        ] {
            assert_eq!(shown_host(&Url::parse(url).unwrap()), host, "{url}");
        }
    }

    #[test]
    fn shows_the_end_of_a_long_host_name_and_refuses_one_that_cannot_exist() {
        let host = |label: &str, times: usize| format!("{}elsewhere.example", label.repeat(times));
        let long = host("claude.ai.", 15);
        let url = address(&format!("https://{long}:8443/login")).unwrap();
        let shown = shown_host(&url);
        assert_eq!(shown.chars().count(), MAX_SHOWN_HOST_CHARS);
        assert!(shown.starts_with('…'), "{shown}");
        assert!(shown.ends_with(".elsewhere.example:8443"), "{shown}");

        let name = |length: usize| format!("{}.example", "a".repeat(length - ".example".len()));
        assert!(address(&format!("https://{}/", name(MAX_HOST_CHARS))).is_ok());
        for refused in [name(MAX_HOST_CHARS + 1), host("claude.ai.", 60)] {
            assert!(
                address(&format!("https://{refused}/")).is_err(),
                "{refused}"
            );
        }
        assert!(address("file:///etc/passwd").is_err());
    }

    #[test]
    fn copies_only_for_somebody_who_uses_the_window_right_now() {
        let ago = |seconds| Some(Duration::from_secs(seconds));
        assert!(may_copy(true, ago(0)));
        assert!(may_copy(true, Some(COPY_WINDOW)));
        assert!(!may_copy(true, ago(11)), "nobody has touched anything");
        assert!(!may_copy(false, ago(0)), "another window is in front");
        assert!(may_copy(true, None));
    }

    #[test]
    fn shows_the_start_of_an_address_too_long_for_a_dialog() {
        let short = Url::parse("https://example.com/?q=%E9%9B%A8").unwrap();
        assert_eq!(shown(&short), short.as_str());
        let long = Url::parse(&format!("https://example.com/{}", "a".repeat(5000))).unwrap();
        let cut = shown(&long);
        assert_eq!(cut.chars().count(), MAX_SHOWN_CHARS + 1);
        assert!(cut.starts_with("https://example.com/aaa") && cut.ends_with('…'));
    }
}
