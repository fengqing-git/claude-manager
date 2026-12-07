//! The WebView2 calls: make a shared buffer, fill it, post it to the page.
#![allow(unsafe_code)]

use std::fmt;

use tauri::Url;
use tauri::webview::PlatformWebview;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY, ICoreWebView2_17, ICoreWebView2Environment12,
};
use webview2_com::take_pwstr;
use windows::core::{Interface, PCWSTR, PWSTR};

#[derive(Debug)]
pub(super) enum PostError {
    Windows(windows::core::Error),
    /// The webview is no longer on one of the app's own pages.
    WrongPage,
    /// WebView2 gave a buffer without an address.
    NoMemory,
    #[cfg(any(debug_assertions, feature = "shared-frames-fault"))]
    Forced,
}

impl fmt::Display for PostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Windows(error) => write!(formatter, "{error}"),
            Self::WrongPage => formatter.write_str("the webview is not on an app page"),
            Self::NoMemory => formatter.write_str("the shared buffer has no memory"),
            #[cfg(any(debug_assertions, feature = "shared-frames-fault"))]
            Self::Forced => formatter.write_str("failure forced for a test"),
        }
    }
}

impl From<windows::core::Error> for PostError {
    fn from(error: windows::core::Error) -> Self {
        Self::Windows(error)
    }
}

/// Whether this runtime has the shared buffer interfaces.
pub(super) fn probe(platform: &PlatformWebview) -> Result<(), windows::core::Error> {
    // SAFETY: both objects belong to this live webview, used on its own thread.
    unsafe {
        platform
            .environment()
            .cast::<ICoreWebView2Environment12>()?;
        platform
            .controller()
            .CoreWebView2()?
            .cast::<ICoreWebView2_17>()?;
    }
    Ok(())
}

/// Posts `bytes` to the page as a read-only shared buffer, with `{channel, index}` as the
/// message the page matches it by. The buffer is closed at once: the page keeps its own
/// mapping until it releases it. Must run on the webview's thread.
pub(super) fn post(
    platform: &PlatformWebview,
    bytes: &[u8],
    channel: u32,
    index: usize,
    is_app_page: impl Fn(&Url) -> bool,
    fault: bool,
) -> Result<(), PostError> {
    // SAFETY: the interfaces belong to this live webview, used on its own thread; the buffer's
    // memory is `bytes.len()` long, as it was asked for, and nothing else holds it yet.
    unsafe {
        let core = platform.controller().CoreWebView2()?;
        let mut source = PWSTR::null();
        core.Source(&mut source)?;
        let is_ours = Url::parse(&take_pwstr(source)).is_ok_and(|url| is_app_page(&url));
        if !is_ours {
            return Err(PostError::WrongPage);
        }
        let environment: ICoreWebView2Environment12 = platform.environment().cast()?;
        let core: ICoreWebView2_17 = core.cast()?;
        let buffer = environment.CreateSharedBuffer(bytes.len() as u64)?;
        let posted = (|| {
            let mut memory = std::ptr::null_mut::<u8>();
            buffer.Buffer(&mut memory)?;
            if memory.is_null() {
                return Err(PostError::NoMemory);
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), memory, bytes.len());
            #[cfg(any(debug_assertions, feature = "shared-frames-fault"))]
            if fault {
                return Err(PostError::Forced);
            }
            #[cfg(not(any(debug_assertions, feature = "shared-frames-fault")))]
            let _ = fault;
            let data: Vec<u16> = format!(r#"{{"channel":{channel},"index":{index}}}"#)
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            core.PostSharedBufferToScript(
                &buffer,
                COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_ONLY,
                PCWSTR(data.as_ptr()),
            )?;
            Ok(())
        })();
        let _ = buffer.Close();
        posted
    }
}
