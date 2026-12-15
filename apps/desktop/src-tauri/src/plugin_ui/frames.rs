//! WebView2 asks the navigation guard about a window's own page alone; its frames ask here. A
//! plugin page loads in a frame only with its ticket, as the guard has it on macOS, so a page
//! can't reload itself or go to another page, its own plugin's or another's.

// WebView2 is a COM API: every call is `unsafe`, on interfaces the webview hands over.
#![allow(unsafe_code)]

use tauri::{AppHandle, Manager, Webview, Wry};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2Controller, ICoreWebView2NavigationStartingEventArgs,
};
use webview2_com::{NavigationStartingEventHandler, take_pwstr};
use windows::core::{PWSTR, Result};

pub(super) fn guard(webview: &Webview<Wry>) {
    let app = webview.app_handle().clone();
    let label = webview.label().to_owned();
    let scheduled = webview.with_webview(move |platform| {
        // SAFETY: the controller belongs to this live webview, on its own thread.
        if let Err(error) = unsafe { watch(&platform.controller(), app, label.clone()) } {
            tracing::error!(%error, window = %label, "could not guard the window's frames");
        }
    });
    if let Err(error) = scheduled {
        tracing::error!(%error, "could not reach the webview to guard its frames");
    }
}

unsafe fn watch(
    controller: &ICoreWebView2Controller,
    app: AppHandle<Wry>,
    window: String,
) -> Result<()> {
    unsafe {
        let webview = controller.CoreWebView2()?;
        let handler = NavigationStartingEventHandler::create(Box::new(move |_, args| match args {
            Some(args) => decide(&args, &app, &window),
            None => Ok(()),
        }));
        let mut token = 0_i64;
        webview.add_FrameNavigationStarting(&handler, &mut token)
    }
}

fn decide(
    args: &ICoreWebView2NavigationStartingEventArgs,
    app: &AppHandle<Wry>,
    window: &str,
) -> Result<()> {
    unsafe {
        let mut uri = PWSTR::null();
        args.Uri(&mut uri)?;
        let uri = take_pwstr(uri);
        if !super::may_load_frame(app, window, &uri) {
            tracing::warn!(
                window,
                "kept a plugin page from loading in a frame without its ticket"
            );
            args.SetCancel(true)?;
        }
        Ok(())
    }
}
