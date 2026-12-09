//! On Windows, hands the page a large frame through a WebView2 shared buffer instead of
//! Tauri's `fetch` of `ipc.localhost`, whose cost grows with the bytes (about 45 MB/s there;
//! `docs/claude-desktop.md`, Windows 的畫面傳遞).
//!
//! It plugs into Tauri's channel interceptor, which sees every message of a webview's channel
//! with its number in the channel's order. A message it takes is posted to the page with the
//! same number, so the page's ordering stays Tauri's; one it fails to post is kept (`stash`)
//! and fetched by the page under that number (`command`, `inline`). A page opts in when it attaches (`offer`), and only
//! once this WebView2 runtime is known to have the interfaces.

pub(crate) mod command;
mod decision;
mod inline;
#[cfg(windows)]
mod intercept;
mod registry;
mod stash;
#[cfg(windows)]
mod webview2;

#[cfg(not(windows))]
use tauri::Webview;

#[cfg(windows)]
pub(crate) use self::intercept::{intercept, offer};
pub(crate) use self::registry::{SharedFrames, Tally};

/// Not Windows: pages never ask for shared buffers, and nothing is intercepted.
#[cfg(not(windows))]
pub(crate) fn offer(_webview: &Webview, _channel: u32, _requested: bool) {}
