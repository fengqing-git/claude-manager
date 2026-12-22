//! macOS: the notice window's page in a panel of its own. Only a panel made as one that does not
//! activate its app can have the keyboard while another app is in front, so that the person
//! writes in a card and goes on where they were; Tauri makes no such window. The one it made
//! stays off the screen, and its page moves into the panel (`adopt`), and back before Tauri takes
//! the window down (`before_close`).
//!
//! WebKit lets a page follow the pointer, for `:hover`, only in the window with the keyboard. The
//! panel therefore passes for that window to those who ask it, for as long as it is on screen; the
//! system, which decides where keys go, does not ask.
#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{
    AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSColor, NSFloatingWindowLevel, NSPanel, NSResponder,
    NSTrackingArea, NSTrackingAreaOptions, NSView, NSWindowAnimationBehavior,
    NSWindowCollectionBehavior, NSWindowStyleMask,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFRetained, CFString, CFType};
use objc2_core_graphics::{
    CGDisplayIsAsleep, CGEventSource, CGEventSourceStateID, CGMainDisplayID, CGMouseButton,
    CGSessionCopyCurrentDictionary,
};
use objc2_foundation::{NSPoint, NSRect, NSSize};
use tauri::WebviewWindow;

use crate::on_top;
use crate::on_top::geometry::{Rect, Screen};
use crate::on_top::mac::{cocoa, ns_window, quartz};

thread_local! {
    /// The panel, while there is one. On the main thread.
    static PANEL: RefCell<Option<Retained<Panel>>> = const { RefCell::new(None) };
}

/// Told whether the panel has the keyboard, whenever that changes.
type OnKeyboard = Box<dyn Fn(bool)>;

struct Ivars {
    /// The person writes in the page: only then may the panel have the keyboard.
    is_wanted: Cell<bool>,
    passes_for_key: Cell<bool>,
    /// The window that had the keyboard before, by its number, when it was one of this app's.
    before: Cell<Option<isize>>,
    on_keyboard: Option<OnKeyboard>,
}

define_class!(
    // SAFETY: NSPanel asks nothing of its subclasses that Panel does not keep: its initializer
    // is called once, and what is overridden here calls the original.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "CMNoticePanel"]
    #[ivars = Ivars]
    struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn can_become_key(&self) -> bool {
            self.ivars().is_wanted.get()
        }

        #[unsafe(method(canBecomeMainWindow))]
        fn can_become_main(&self) -> bool {
            false
        }

        #[unsafe(method(isKeyWindow))]
        fn is_key(&self) -> bool {
            self.ivars().passes_for_key.get() || self.has_keyboard()
        }

        #[unsafe(method(becomeKeyWindow))]
        fn become_key(&self) {
            // SAFETY: NSWindow's own, which takes nothing.
            let () = unsafe { msg_send![super(self), becomeKeyWindow] };
            self.tell(true);
        }

        #[unsafe(method(resignKeyWindow))]
        fn resign_key(&self) {
            self.ivars().is_wanted.set(false);
            // SAFETY: as above.
            let () = unsafe { msg_send![super(self), resignKeyWindow] };
            self.tell(false);
        }
    }
);

impl Panel {
    fn new(
        main_thread: MainThreadMarker,
        frame: NSRect,
        on_keyboard: Option<OnKeyboard>,
    ) -> Retained<Self> {
        let panel = Self::alloc(main_thread).set_ivars(Ivars {
            is_wanted: Cell::new(false),
            passes_for_key: Cell::new(false),
            before: Cell::new(None),
            on_keyboard,
        });
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        // SAFETY: NSPanel's designated initializer, on a freshly allocated instance.
        let panel: Retained<Self> = unsafe {
            msg_send![
                super(panel),
                initWithContentRect: frame,
                styleMask: style,
                backing: NSBackingStoreType::Buffered,
                defer: false
            ]
        };
        // SAFETY: it is kept here, and let go here.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setOpaque(false);
        panel.setBackgroundColor(Some(&NSColor::clearColor()));
        panel.setHasShadow(false);
        panel.setIgnoresMouseEvents(true);
        panel.setAnimationBehavior(NSWindowAnimationBehavior::None);
        panel.setExcludedFromWindowsMenu(true);
        panel.setMovable(false);
        // Also while the app shows a dialog, is hidden (⌘H) or behind.
        panel.setWorksWhenModal(true);
        panel.setCanHide(false);
        panel.setHidesOnDeactivate(false);
        // Under the Dock, which may come up over it, and over everything of an app. On every
        // Space and beside full-screen apps, and nothing ⌘` stops at.
        panel.setLevel(NSFloatingWindowLevel);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        panel
    }

    /// Whether keys really come here.
    fn has_keyboard(&self) -> bool {
        // SAFETY: NSWindow's own, which takes nothing.
        unsafe { msg_send![super(self), isKeyWindow] }
    }

    fn tell(&self, has_it: bool) {
        if let Some(on_keyboard) = &self.ivars().on_keyboard {
            on_keyboard(has_it);
        }
    }

    /// The page's webview, in the view wry keeps it in.
    fn webview(&self) -> Option<Retained<NSView>> {
        self.contentView()?.subviews().firstObject()
    }

    fn order_front(&self) {
        // First: WebKit asks as the panel comes on screen.
        self.ivars().passes_for_key.set(true);
        self.orderFrontRegardless();
    }

    fn order_out(&self) {
        self.ivars().passes_for_key.set(false);
        self.orderOut(None);
    }
}

fn panel() -> Option<Retained<Panel>> {
    PANEL.with_borrow(Clone::clone)
}

/// The main window's frame, which macOS keeps while it is closed or in the Dock.
pub(super) fn whereabouts(main: &WebviewWindow) -> Option<Rect> {
    on_top::frame(main)
}

/// The page counts in points, as the screen does.
pub(super) fn page_screen(_: Option<&WebviewWindow>, screen: &Screen) -> Screen {
    *screen
}

/// On the main thread: moves the page of `window` into a panel at `frame`, not on screen yet.
pub(super) fn adopt(window: &WebviewWindow, frame: Rect, on_keyboard: OnKeyboard) {
    let (Some(main_thread), Some(made), Some(frame)) = (
        MainThreadMarker::new(),
        ns_window(window),
        cocoa(window, frame),
    ) else {
        return;
    };
    let Some(page) = made.contentView() else {
        return;
    };
    let panel = Panel::new(main_thread, frame, Some(on_keyboard));
    made.setContentView(Some(&NSView::new(main_thread)));
    panel.setContentView(Some(&page));
    if let Some(webview) = panel.webview() {
        follow_pointer(&webview);
    }
    PANEL.set(Some(panel));
}

/// WebKit hears of the pointer only in the window with the keyboard. Whoever hears it there
/// hears it here too, whichever window has it.
fn follow_pointer(webview: &NSView) {
    let listener = webview
        .trackingAreas()
        .to_vec()
        .into_iter()
        .filter(|area| area.options().contains(NSTrackingAreaOptions::MouseMoved))
        .find_map(|area| area.owner());
    let itself: &AnyObject = webview;
    let listener = listener.as_deref().unwrap_or(itself);
    let options = NSTrackingAreaOptions::MouseMoved
        | NSTrackingAreaOptions::MouseEnteredAndExited
        | NSTrackingAreaOptions::ActiveAlways
        | NSTrackingAreaOptions::InVisibleRect;
    // SAFETY: the owner answers these events already, for WebKit's own area or as any view does.
    let area = unsafe {
        NSTrackingArea::initWithRect_options_owner_userInfo(
            NSTrackingArea::alloc(),
            NSRect::ZERO,
            options,
            Some(listener),
            None,
        )
    };
    webview.addTrackingArea(&area);
}

/// On the main thread, as all below: shows the panel at `frame` without the app coming forward.
pub(super) fn show(window: &WebviewWindow, frame: Rect) {
    if let Some(panel) = panel() {
        move_to(window, frame);
        panel.order_front();
    }
}

pub(super) fn move_to(window: &WebviewWindow, frame: Rect) {
    if let (Some(panel), Some(frame)) = (panel(), cocoa(window, frame)) {
        panel.setFrame_display(frame, true);
    }
}

pub(super) fn hide(_: &WebviewWindow) {
    if let Some(panel) = panel() {
        give_back(&panel);
        panel.order_out();
        panel.setIgnoresMouseEvents(true);
    }
}

pub(super) fn frame(window: &WebviewWindow) -> Option<Rect> {
    quartz(window, panel()?.frame())
}

/// The page goes back into the window it was made in (none when that is gone already), and the
/// panel closes.
pub(super) fn before_close(window: Option<&WebviewWindow>) {
    let Some(panel) = PANEL.take() else {
        return;
    };
    panel.order_out();
    if let (Some(made), Some(page)) = (window.and_then(ns_window), panel.contentView()) {
        panel.setContentView(None);
        made.setContentView(Some(&page));
    }
    panel.close();
}

/// The whole window is there; what lets clicks through is `take_clicks`.
pub(super) fn shape(_: &WebviewWindow, _: &[Rect]) {}

/// Whether clicks stay here or go to what is below.
pub(super) fn take_clicks(takes: bool) {
    if let Some(panel) = panel() {
        panel.setIgnoresMouseEvents(!takes);
    }
}

/// The person went into a field of the page.
pub(super) fn take_keyboard(_: &WebviewWindow) {
    let (Some(main_thread), Some(panel)) = (MainThreadMarker::new(), panel()) else {
        return;
    };
    let own = panel.ivars();
    if !panel.has_keyboard() {
        let app = NSApplication::sharedApplication(main_thread);
        // Asked now: with the keyboard in the panel the app counts as active, whichever is in front.
        let before = app.keyWindow().filter(|_| app.isActive());
        own.before.set(before.map(|key| key.windowNumber()));
        own.is_wanted.set(true);
        // It would not become what it says it is.
        own.passes_for_key.set(false);
        panel.makeKeyWindow();
        own.passes_for_key.set(panel.isVisible());
    }
    if let Some(webview) = panel.webview() {
        let responder: &NSResponder = &webview;
        panel.makeFirstResponder(Some(responder));
    }
}

pub(super) fn give_keyboard_back(_: &WebviewWindow) {
    if let Some(panel) = panel() {
        give_back(&panel);
    }
}

/// The panel tells by itself.
pub(super) fn keyboard_is_here(_: &WebviewWindow) -> Option<bool> {
    None
}

/// The keyboard goes back: to the window of this app's that had it, or to the app in front.
fn give_back(panel: &Panel) {
    let own = panel.ivars();
    own.is_wanted.set(false);
    if !panel.has_keyboard() {
        return;
    }
    let app = NSApplication::sharedApplication(panel.mtm());
    let before = own
        .before
        .take()
        .and_then(|number| app.windowWithWindowNumber(number))
        .filter(|before| before.isVisible() && before.canBecomeKeyWindow());
    match before {
        Some(before) => before.makeKeyWindow(),
        None => step_aside(panel.mtm()),
    }
    if panel.has_keyboard() {
        // A panel that leaves the screen has no keyboard. It is back before the screen is drawn.
        panel.order_out();
        panel.order_front();
    }
}

/// Takes the keyboard from the panel with another one that nobody sees and that is gone at once,
/// when the system gives it back to the app in front. The panel itself stays as it is.
fn step_aside(main_thread: MainThreadMarker) {
    let unseen = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
    let other = Panel::new(main_thread, unseen, None);
    other.setAlphaValue(0.0);
    other.ivars().is_wanted.set(true);
    other.makeKeyAndOrderFront(None);
    other.order_out();
    other.close();
}

/// Whether a mouse button is down. Any thread.
pub(super) fn is_pressed() -> bool {
    [
        CGMouseButton::Left,
        CGMouseButton::Right,
        CGMouseButton::Center,
    ]
    .into_iter()
    .any(|button| CGEventSource::button_state(CGEventSourceStateID::CombinedSessionState, button))
}

/// Whether nobody would see a card: the screen is locked or asleep, or another person's session
/// is on it.
pub(super) fn is_away() -> bool {
    CGDisplayIsAsleep(CGMainDisplayID()) || is_locked()
}

fn is_locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else {
        return false;
    };
    // SAFETY: the window server's dictionary of this session has strings for keys.
    let session: CFRetained<CFDictionary<CFString, CFType>> =
        unsafe { CFRetained::cast_unchecked(session) };
    let is = |key: &'static str| {
        let value = session.get(&CFString::from_static_str(key))?;
        value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
    };
    is("CGSSessionScreenIsLocked") == Some(true) || is("kCGSSessionOnConsoleKey") == Some(false)
}
