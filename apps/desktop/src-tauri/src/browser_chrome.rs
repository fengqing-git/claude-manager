//! Keeps the app's webviews from acting like a browser. The page turns the right-click menu
//! off everywhere but text fields, selected text, and the terminal (`src/app/useContextMenuGuard.ts`);
//! on Windows the shell also trims WebView2's own menu to the editing items and turns off its
//! browser keys (reload, print, back, find, view source), so they reach the page and the
//! terminal instead. WKWebView on macOS has no browser keys and shows the system's text menu.

use tauri::{WebviewWindow, Wry};

/// The native menu items worth keeping: editing text, nothing that browses or inspects.
#[cfg(any(windows, test))]
const KEPT_ITEMS: [&str; 4] = ["cut", "copy", "paste", "selectAll"];

/// One item of a native context menu, as far as trimming it goes.
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MenuEntry<'a> {
    Item(&'a str),
    Separator,
}

/// The positions of the entries to keep: the editing items, with separators only between
/// them, never doubled or at either end. Empty when nothing worth showing is left.
#[cfg(any(windows, test))]
pub(crate) fn kept_entries(entries: &[MenuEntry<'_>]) -> Vec<usize> {
    let mut kept = Vec::new();
    // A separator after a kept item, waiting for another kept item to stand between.
    let mut separator = None;
    for (index, entry) in entries.iter().enumerate() {
        match entry {
            MenuEntry::Item(name) if KEPT_ITEMS.contains(name) => {
                kept.extend(separator.take());
                kept.push(index);
            }
            MenuEntry::Item(_) => {}
            MenuEntry::Separator if !kept.is_empty() => {
                separator = separator.or(Some(index));
            }
            MenuEntry::Separator => {}
        }
    }
    kept
}

/// Applies the above to a window's webview, once it exists.
pub(crate) fn tame(window: &WebviewWindow<Wry>) {
    #[cfg(windows)]
    windows::tame(window);
    #[cfg(not(windows))]
    let _ = window;
}

#[cfg(windows)]
// WebView2 is a COM API: every call is `unsafe`, on interfaces the webview hands over.
#[allow(unsafe_code)]
mod windows {
    use tauri::{WebviewWindow, Wry};
    use webview2_com::ContextMenuRequestedEventHandler;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
        ICoreWebView2_11, ICoreWebView2ContextMenuRequestedEventArgs, ICoreWebView2Controller,
        ICoreWebView2Settings3,
    };
    use webview2_com::take_pwstr;
    use windows::core::{BOOL, Interface, PWSTR, Result};

    use super::{MenuEntry, kept_entries};

    pub(super) fn tame(window: &WebviewWindow<Wry>) {
        let label = window.label().to_owned();
        let scheduled = window.with_webview(move |webview| {
            // SAFETY: the controller belongs to this live webview, on its own thread.
            if let Err(error) = unsafe { configure(&webview.controller()) } {
                tracing::warn!(%error, window = %label, "could not tame the webview");
            }
        });
        if let Err(error) = scheduled {
            tracing::warn!(%error, "could not reach the webview");
        }
    }

    unsafe fn configure(controller: &ICoreWebView2Controller) -> Result<()> {
        unsafe {
            let webview = controller.CoreWebView2()?;
            let settings: ICoreWebView2Settings3 = webview.Settings()?.cast()?;
            settings.SetAreBrowserAcceleratorKeysEnabled(false)?;
            let webview: ICoreWebView2_11 = webview.cast()?;
            let handler =
                ContextMenuRequestedEventHandler::create(Box::new(|_, args| match args {
                    Some(args) => trim(&args),
                    None => Ok(()),
                }));
            let mut token = 0_i64;
            webview.add_ContextMenuRequested(&handler, &mut token)
        }
    }

    /// Leaves only the editing items; with none of them, no menu at all.
    fn trim(args: &ICoreWebView2ContextMenuRequestedEventArgs) -> Result<()> {
        unsafe {
            let target = args.ContextMenuTarget()?;
            let mut editable = BOOL(0);
            let mut selection = BOOL(0);
            target.IsEditable(&mut editable)?;
            target.HasSelection(&mut selection)?;
            if !editable.as_bool() && !selection.as_bool() {
                return args.SetHandled(true);
            }
            let items = args.MenuItems()?;
            let mut count = 0_u32;
            items.Count(&mut count)?;
            let mut names = Vec::with_capacity(count as usize);
            for index in 0..count {
                let item = items.GetValueAtIndex(index)?;
                let mut kind = COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND::default();
                item.Kind(&mut kind)?;
                if kind == COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR {
                    names.push(None);
                } else {
                    let mut name = PWSTR::null();
                    item.Name(&mut name)?;
                    names.push(Some(take_pwstr(name)));
                }
            }
            let entries: Vec<MenuEntry<'_>> = names
                .iter()
                .map(|name| match name {
                    Some(name) => MenuEntry::Item(name),
                    None => MenuEntry::Separator,
                })
                .collect();
            let kept = kept_entries(&entries);
            if kept.is_empty() {
                return args.SetHandled(true);
            }
            // From the end, so the positions still to visit stay valid.
            for index in (0..count).rev() {
                if !kept.contains(&(index as usize)) {
                    items.RemoveValueAtIndex(index)?;
                }
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::MenuEntry::{Item, Separator};
    use super::*;

    #[test]
    fn a_text_field_keeps_only_its_editing_items() {
        let menu = [
            Item("emoji"),
            Separator,
            Item("undo"),
            Item("redo"),
            Separator,
            Item("cut"),
            Item("copy"),
            Item("paste"),
            Item("pasteAndMatchStyle"),
            Item("selectAll"),
            Separator,
            Item("spellcheck"),
            Separator,
            Item("inspectElement"),
        ];
        let kept: Vec<_> = kept_entries(&menu)
            .into_iter()
            .map(|index| menu[index])
            .collect();
        assert_eq!(
            kept,
            [Item("cut"), Item("copy"), Item("paste"), Item("selectAll")]
        );
    }

    #[test]
    fn selected_text_keeps_copy_and_a_separator_only_between_kept_items() {
        let menu = [
            Item("copy"),
            Separator,
            Item("webSelect"),
            Separator,
            Item("selectAll"),
            Separator,
            Item("print"),
        ];
        let kept: Vec<_> = kept_entries(&menu)
            .into_iter()
            .map(|index| menu[index])
            .collect();
        assert_eq!(kept, [Item("copy"), Separator, Item("selectAll")]);
    }

    #[test]
    fn a_page_menu_keeps_nothing() {
        let menu = [
            Item("back"),
            Item("reload"),
            Separator,
            Item("saveAs"),
            Item("print"),
            Separator,
            Item("other"),
        ];
        assert!(kept_entries(&menu).is_empty());
    }
}
