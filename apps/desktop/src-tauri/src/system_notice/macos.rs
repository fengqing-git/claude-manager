//! macOS: the User Notifications framework, only to hear a click. It stops a process that is
//! not an app bundle, so nothing is asked of it outside one.

#![allow(unsafe_code)]

use std::sync::OnceLock;

use block2::DynBlock;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AllocAnyThread, define_class, msg_send};
use objc2_foundation::{NSBundle, NSObject, NSObjectProtocol};
use objc2_user_notifications::{
    UNNotificationResponse, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

/// Told the clicked notification's id.
type Opener = Box<dyn Fn(&str) + Send + Sync>;

/// What a click on a notification does.
static OPENER: OnceLock<Opener> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements and Listener implements no Drop.
    #[unsafe(super(NSObject))]
    #[name = "CMSystemNoticeListener"]
    struct Listener;

    // SAFETY: NSObjectProtocol has no requirements beyond being an NSObject.
    unsafe impl NSObjectProtocol for Listener {}

    // SAFETY: the method has the signature the protocol declares for it.
    unsafe impl UNUserNotificationCenterDelegate for Listener {
        // macOS makes the app active but shows nothing by itself; with the window closed (and
        // maybe no Dock icon), the window has to come up.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            handler: &DynBlock<dyn Fn()>,
        ) {
            if let Some(open) = OPENER.get() {
                open(&response.notification().request().identifier().to_string());
            }
            handler.call(());
        }
    }
);

impl Listener {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's init on a freshly allocated instance.
        unsafe { msg_send![super(this), init] }
    }
}

/// Has a click on any of the app's notifications run `open`. Once, at launch, as the framework
/// asks: a click may be what launched the app.
pub(super) fn open_on_click(open: Opener) {
    if !is_app_bundle() || OPENER.set(open).is_err() {
        return;
    }
    let listener = Listener::new();
    UNUserNotificationCenter::currentNotificationCenter()
        .setDelegate(Some(ProtocolObject::from_ref(&*listener)));
    // The center holds its delegate weakly; this one lives as long as the app.
    let _ = Retained::into_raw(listener);
}

/// Whether this process runs from an app bundle with an identifier, which the framework needs.
fn is_app_bundle() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
}
