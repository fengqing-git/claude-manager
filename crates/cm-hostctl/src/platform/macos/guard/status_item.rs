//! The menu bar item: an icon that says this computer is being controlled, with the status
//! and a stop item in its menu.

#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSStatusBar, NSStatusItem,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString, ns_string};

use super::super::super::GuardView;

/// SF Symbol shown in the menu bar; a template image, so it follows the menu bar's colors.
const SYMBOL: &str = "cursorarrow.rays";
/// Shown instead when the symbol is unavailable.
const FALLBACK_TITLE: &str = "◉";

define_class!(
    // SAFETY: NSObject has no subclassing requirements and StopTarget implements no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "CMHostControlStopTarget"]
    #[ivars = Arc<AtomicBool>]
    struct StopTarget;

    impl StopTarget {
        // SAFETY: the signature matches an NSMenuItem action (`-(void)stop:(id)sender`).
        #[unsafe(method(stop:))]
        fn stop(&self, _sender: Option<&AnyObject>) {
            self.ivars().store(true, Ordering::SeqCst);
        }
    }

    // SAFETY: NSObjectProtocol has no requirements beyond being an NSObject.
    unsafe impl NSObjectProtocol for StopTarget {}
);

impl StopTarget {
    fn new(mtm: MainThreadMarker, requested: Arc<AtomicBool>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(requested);
        // SAFETY: NSObject's init on a freshly allocated instance with its ivars set.
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) struct StatusItem {
    item: Retained<NSStatusItem>,
    status: Retained<NSMenuItem>,
    stop: Retained<NSMenuItem>,
    /// Menu items hold their target weakly; this keeps it alive.
    _target: Retained<StopTarget>,
    mtm: MainThreadMarker,
}

impl StatusItem {
    /// Shows the item; choosing the stop item sets `requested`.
    pub(super) fn show(mtm: MainThreadMarker, requested: Arc<AtomicBool>) -> Self {
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        let target = StopTarget::new(mtm, requested);

        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let status = NSMenuItem::new(mtm);
        status.setEnabled(false);
        menu.addItem(&status);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        // SAFETY: `stop:` is implemented by the target set right after, with the signature a
        // menu item action has.
        let stop = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                ns_string!(""),
                Some(sel!(stop:)),
                ns_string!("."),
            )
        };
        // Shows the global shortcut next to the item, where people look for it.
        stop.setKeyEquivalentModifierMask(
            NSEventModifierFlags::Control
                | NSEventModifierFlags::Option
                | NSEventModifierFlags::Command,
        );
        // SAFETY: the target responds to the item's action and outlives the menu (see field).
        unsafe { stop.setTarget(Some(&target)) };
        menu.addItem(&stop);
        item.setMenu(Some(&menu));

        if let Some(button) = item.button(mtm) {
            match NSImage::imageWithSystemSymbolName_accessibilityDescription(
                &NSString::from_str(SYMBOL),
                None,
            ) {
                Some(image) => {
                    image.setTemplate(true);
                    button.setImage(Some(&image));
                }
                None => button.setTitle(&NSString::from_str(FALLBACK_TITLE)),
            }
        }
        Self {
            item,
            status,
            stop,
            _target: target,
            mtm,
        }
    }

    pub(super) fn update(&self, view: &GuardView) {
        let status = NSString::from_str(&view.status);
        self.status.setTitle(&status);
        self.stop.setTitle(&NSString::from_str(&view.stop_label));
        if let Some(button) = self.item.button(self.mtm) {
            button.setToolTip(Some(&status));
            if let Some(image) = button.image() {
                image.setAccessibilityDescription(Some(&status));
            }
        }
    }

    pub(super) fn remove(self) {
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
