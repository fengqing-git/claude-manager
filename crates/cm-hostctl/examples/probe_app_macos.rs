//! A small AppKit window for checking cm-hostctl's macOS desktop by hand: a button, a
//! checkbox, a text field, a list and an event pad. Every event it receives is printed to
//! stdout, one line each, so a check compares what a tool did with what the app saw.
//!
//! Run: `cargo run -p cm-hostctl --example probe_app_macos` (opens a window; macOS only).
//! The first line is `ready pid=… window=… frame=…` with the window's id and frame in the
//! global space the tools use. Points printed by the pad are in that space too.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    probe::run();
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod probe {
    use std::cell::Cell;

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, ProtocolObject};
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
    use objc2_app_kit::{
        NSAccessibility, NSAccessibilityGroupRole, NSApplication, NSApplicationActivationPolicy,
        NSBackingStoreType, NSButton, NSColor, NSControlTextEditingDelegate, NSEvent,
        NSEventModifierFlags, NSMenu, NSMenuItem, NSRectFill, NSResponder, NSScrollView,
        NSTableColumn, NSTableView, NSTableViewDataSource, NSTableViewDelegate, NSTextField,
        NSTextFieldDelegate, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
    };
    use objc2_foundation::{
        NSInteger, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
        ns_string,
    };

    const ROWS: NSInteger = 30;

    pub(super) fn run() {
        let Some(mtm) = MainThreadMarker::new() else {
            eprintln!("the probe has to run on the main thread");
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        install_edit_menu(mtm, &app);
        let probe = Probe::new(mtm);
        let window = build_window(mtm, &probe);
        window.makeKeyAndOrderFront(None);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
        let frame = global_rect(window.frame());
        println!(
            "ready pid={} window={} frame=({:.0},{:.0},{:.0},{:.0})",
            std::process::id(),
            window.windowNumber(),
            frame.origin.x,
            frame.origin.y,
            frame.size.width,
            frame.size.height
        );
        app.run();
    }

    /// A standard Edit menu: text fields take Cmd+A, Cmd+C and the rest from its key
    /// equivalents, as in any real application.
    fn install_edit_menu(mtm: MainThreadMarker, app: &NSApplication) {
        let bar = NSMenu::new(mtm);
        bar.addItem(&NSMenuItem::new(mtm));
        let edit = NSMenu::initWithTitle(NSMenu::alloc(mtm), ns_string!("Edit"));
        for (title, action, key) in [
            ("Cut", sel!(cut:), "x"),
            ("Copy", sel!(copy:), "c"),
            ("Paste", sel!(paste:), "v"),
            ("Select All", sel!(selectAll:), "a"),
        ] {
            // SAFETY: the selectors are standard responder actions with the usual signature.
            let item = unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(action),
                    &NSString::from_str(key),
                )
            };
            edit.addItem(&item);
        }
        let edit_item = NSMenuItem::new(mtm);
        edit_item.setSubmenu(Some(&edit));
        bar.addItem(&edit_item);
        app.setMainMenu(Some(&bar));
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(width, height))
    }

    /// AppKit's screen space (origin bottom left of the main screen) to the global space the
    /// tools use (origin top left, y down).
    fn global_point(point: NSPoint) -> NSPoint {
        let main_height =
            objc2_core_graphics::CGDisplayBounds(objc2_core_graphics::CGMainDisplayID())
                .size
                .height;
        NSPoint::new(point.x, main_height - point.y)
    }

    fn global_rect(frame: NSRect) -> NSRect {
        let top_left = global_point(NSPoint::new(
            frame.origin.x,
            frame.origin.y + frame.size.height,
        ));
        NSRect::new(top_left, frame.size)
    }

    fn build_window(mtm: MainThreadMarker, probe: &Probe) -> Retained<NSWindow> {
        let style = NSWindowStyleMask::Titled
            | NSWindowStyleMask::Closable
            | NSWindowStyleMask::Miniaturizable
            | NSWindowStyleMask::Resizable;
        // SAFETY: a freshly allocated window with valid arguments; it is kept alive by the
        // returned Retained, not released on close.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect(200.0, 200.0, 520.0, 440.0),
                style,
                NSBackingStoreType::Buffered,
                false,
            );
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(ns_string!("cm-hostctl probe"));
        window.setDelegate(Some(ProtocolObject::from_ref(probe)));
        let Some(content) = window.contentView() else {
            return window;
        };

        // SAFETY: the target implements both actions and outlives the window (see `run`).
        let (button, checkbox) = unsafe {
            (
                NSButton::buttonWithTitle_target_action(
                    ns_string!("Press me"),
                    Some(probe),
                    Some(sel!(buttonPressed:)),
                    mtm,
                ),
                NSButton::checkboxWithTitle_target_action(
                    ns_string!("Check me"),
                    Some(probe),
                    Some(sel!(checkboxToggled:)),
                    mtm,
                ),
            )
        };
        button.setFrame(rect(20.0, 392.0, 120.0, 32.0));
        checkbox.setFrame(rect(160.0, 396.0, 160.0, 24.0));
        content.addSubview(&button);
        content.addSubview(&checkbox);

        let field = NSTextField::textFieldWithString(ns_string!(""), mtm);
        field.setPlaceholderString(Some(ns_string!("Type here")));
        field.setFrame(rect(20.0, 352.0, 480.0, 24.0));
        // SAFETY: the delegate outlives the field (see `run`).
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(probe))) };
        content.addSubview(&field);

        let table = NSTableView::new(mtm);
        let column =
            NSTableColumn::initWithIdentifier(NSTableColumn::alloc(mtm), ns_string!("item"));
        column.setWidth(440.0);
        table.addTableColumn(&column);
        table.setHeaderView(None);
        // SAFETY: data source and delegate outlive the table (see `run`).
        unsafe {
            table.setDataSource(Some(ProtocolObject::from_ref(probe)));
            table.setDelegate(Some(ProtocolObject::from_ref(probe)));
        }
        let scroll = NSScrollView::new(mtm);
        scroll.setFrame(rect(20.0, 190.0, 480.0, 150.0));
        scroll.setHasVerticalScroller(true);
        scroll.setDocumentView(Some(&table));
        content.addSubview(&scroll);

        let pad = EventPad::new(mtm, rect(20.0, 20.0, 480.0, 160.0));
        content.addSubview(&pad);
        window
    }

    fn modifier_names(flags: NSEventModifierFlags) -> String {
        let names: Vec<&str> = [
            (NSEventModifierFlags::Control, "ctrl"),
            (NSEventModifierFlags::Option, "alt"),
            (NSEventModifierFlags::Shift, "shift"),
            (NSEventModifierFlags::Command, "cmd"),
            (NSEventModifierFlags::Function, "fn"),
        ]
        .into_iter()
        .filter(|(flag, _)| flags.contains(*flag))
        .map(|(_, name)| name)
        .collect();
        if names.is_empty() {
            "none".to_owned()
        } else {
            names.join("+")
        }
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements and Probe implements no Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "CMHostControlProbe"]
        #[ivars = Cell<u32>]
        struct Probe;

        impl Probe {
            // SAFETY (for both actions): the signature of a control action.
            #[unsafe(method(buttonPressed:))]
            fn button_pressed(&self, _sender: Option<&AnyObject>) {
                self.ivars().set(self.ivars().get() + 1);
                println!("button pressed count={}", self.ivars().get());
            }

            #[unsafe(method(checkboxToggled:))]
            fn checkbox_toggled(&self, sender: Option<&NSButton>) {
                let state = sender.map_or(-1, |button| button.state());
                println!("checkbox state={state}");
            }
        }

        // SAFETY (for the protocol implementations below): the protocols have no
        // requirements beyond NSObject, and each method has its selector's signature.
        unsafe impl NSObjectProtocol for Probe {}

        unsafe impl NSWindowDelegate for Probe {
            #[unsafe(method(windowWillClose:))]
            fn window_will_close(&self, _notification: &NSNotification) {
                println!("window closed");
                NSApplication::sharedApplication(self.mtm()).terminate(None);
            }
        }

        unsafe impl NSControlTextEditingDelegate for Probe {
            #[unsafe(method(controlTextDidChange:))]
            fn control_text_did_change(&self, notification: &NSNotification) {
                let text = notification
                    .object()
                    .and_then(|object| object.downcast::<NSTextField>().ok())
                    .map(|field| field.stringValue().to_string())
                    .unwrap_or_default();
                println!("text changed value={text:?}");
            }
        }

        unsafe impl NSTextFieldDelegate for Probe {}

        unsafe impl NSTableViewDataSource for Probe {
            #[unsafe(method(numberOfRowsInTableView:))]
            fn number_of_rows(&self, _table: &NSTableView) -> NSInteger {
                ROWS
            }

            #[unsafe(method_id(tableView:objectValueForTableColumn:row:))]
            fn object_value(
                &self,
                _table: &NSTableView,
                _column: Option<&NSTableColumn>,
                row: NSInteger,
            ) -> Option<Retained<AnyObject>> {
                Some(Retained::into_super(Retained::into_super(NSString::from_str(&format!(
                    "Item {}",
                    row + 1
                )))))
            }
        }

        unsafe impl NSTableViewDelegate for Probe {
            #[unsafe(method(tableViewSelectionDidChange:))]
            fn selection_did_change(&self, notification: &NSNotification) {
                let row = notification
                    .object()
                    .and_then(|object| object.downcast::<NSTableView>().ok())
                    .map_or(-1, |table| table.selectedRow());
                println!("list selected row={row} item=\"Item {}\"", row + 1);
            }
        }
    );

    impl Probe {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(Cell::new(0));
            // SAFETY: NSObject's init on a freshly allocated instance with its ivars set.
            unsafe { msg_send![super(this), init] }
        }
    }

    define_class!(
        // SAFETY: NSView has no subclassing requirements and EventPad implements no Drop.
        #[unsafe(super(NSView, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "CMHostControlEventPad"]
        struct EventPad;

        // SAFETY (for every method below): each overrides the NSView or NSResponder method
        // of the same selector with its signature.
        impl EventPad {
            #[unsafe(method(acceptsFirstResponder))]
            fn accepts_first_responder(&self) -> bool {
                true
            }

            #[unsafe(method(acceptsFirstMouse:))]
            fn accepts_first_mouse(&self, _event: Option<&NSEvent>) -> bool {
                true
            }

            #[unsafe(method(drawRect:))]
            fn draw_rect(&self, _dirty: NSRect) {
                NSColor::quaternaryLabelColor().set();
                NSRectFill(self.bounds());
            }

            #[unsafe(method(mouseDown:))]
            fn mouse_down(&self, event: &NSEvent) {
                if let Some(window) = self.window() {
                    window.makeFirstResponder(Some(self));
                }
                self.report_mouse("mouseDown", event);
            }

            #[unsafe(method(mouseUp:))]
            fn mouse_up(&self, event: &NSEvent) {
                self.report_mouse("mouseUp", event);
            }

            #[unsafe(method(mouseDragged:))]
            fn mouse_dragged(&self, event: &NSEvent) {
                self.report_mouse("mouseDragged", event);
            }

            #[unsafe(method(rightMouseDown:))]
            fn right_mouse_down(&self, event: &NSEvent) {
                self.report_mouse("rightMouseDown", event);
            }

            #[unsafe(method(rightMouseUp:))]
            fn right_mouse_up(&self, event: &NSEvent) {
                self.report_mouse("rightMouseUp", event);
            }

            #[unsafe(method(rightMouseDragged:))]
            fn right_mouse_dragged(&self, event: &NSEvent) {
                self.report_mouse("rightMouseDragged", event);
            }

            #[unsafe(method(otherMouseDown:))]
            fn other_mouse_down(&self, event: &NSEvent) {
                self.report_mouse("otherMouseDown", event);
            }

            #[unsafe(method(otherMouseUp:))]
            fn other_mouse_up(&self, event: &NSEvent) {
                self.report_mouse("otherMouseUp", event);
            }

            #[unsafe(method(scrollWheel:))]
            fn scroll_wheel(&self, event: &NSEvent) {
                println!(
                    "pad scrollWheel dx={:.1} dy={:.1} precise={} at={}",
                    event.scrollingDeltaX(),
                    event.scrollingDeltaY(),
                    event.hasPreciseScrollingDeltas(),
                    self.global_location(event)
                );
            }

            #[unsafe(method(keyDown:))]
            fn key_down(&self, event: &NSEvent) {
                self.report_key("keyDown", event);
            }

            #[unsafe(method(keyUp:))]
            fn key_up(&self, event: &NSEvent) {
                self.report_key("keyUp", event);
            }

            #[unsafe(method(flagsChanged:))]
            fn flags_changed(&self, event: &NSEvent) {
                println!(
                    "pad flagsChanged code={} modifiers={}",
                    event.keyCode(),
                    modifier_names(event.modifierFlags())
                );
            }
        }
    );

    impl EventPad {
        fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: NSView's designated initialiser on a freshly allocated instance.
            let pad: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: frame] };
            pad.setAccessibilityElement(true);
            // SAFETY: NSAccessibilityGroupRole is an immutable constant AppKit initialises at
            // load.
            pad.setAccessibilityRole(Some(unsafe { NSAccessibilityGroupRole }));
            pad.setAccessibilityLabel(Some(ns_string!("Event pad")));
            pad
        }

        fn global_location(&self, event: &NSEvent) -> String {
            let Some(window) = self.window() else {
                return "unknown".to_owned();
            };
            let point = global_point(window.convertPointToScreen(event.locationInWindow()));
            format!("({:.1},{:.1})", point.x, point.y)
        }

        fn report_mouse(&self, kind: &str, event: &NSEvent) {
            println!(
                "pad {kind} button={} clicks={} at={} modifiers={}",
                event.buttonNumber(),
                event.clickCount(),
                self.global_location(event),
                modifier_names(event.modifierFlags())
            );
        }

        fn report_key(&self, kind: &str, event: &NSEvent) {
            let characters = event
                .characters()
                .map(|text| text.to_string())
                .unwrap_or_default();
            println!(
                "pad {kind} code={} characters={characters:?} modifiers={}",
                event.keyCode(),
                modifier_names(event.modifierFlags())
            );
        }
    }
}
