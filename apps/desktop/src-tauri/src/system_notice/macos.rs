//! macOS: the User Notifications framework. It stops a process that is not an app bundle, so
//! nothing is posted outside one. The person is asked for permission the first time a
//! notification is due, not before; once allowed, it shows even while the app is in front.
//! Clicking one brings the window up, Dock icon and all.

#![allow(unsafe_code)]

use std::sync::{Arc, Mutex, Once, OnceLock, PoisonError};

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2::{AllocAnyThread, define_class, msg_send};
use objc2_foundation::{NSBundle, NSError, NSObject, NSObjectProtocol, NSString};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNNotificationSound, UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};

use super::SystemNote;

/// Told the clicked notification's id.
type Opener = Box<dyn Fn(&str) + Send + Sync>;

/// Told whether a notification reached Notification Center.
pub(super) type Answer = Box<dyn FnOnce(bool) + Send>;

/// An [`Answer`] the framework's callbacks share; the first word counts.
#[derive(Clone)]
struct Reply(Arc<Mutex<Option<Answer>>>);

impl Reply {
    fn new(answer: Option<Answer>) -> Self {
        Self(Arc::new(Mutex::new(answer)))
    }

    fn send(&self, is_shown: bool) {
        let answer = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(answer) = answer {
            answer(is_shown);
        }
    }
}

/// What a click on a notification does.
static OPENER: OnceLock<Opener> = OnceLock::new();

define_class!(
    // SAFETY: NSObject has no subclassing requirements and Presenter implements no Drop.
    #[unsafe(super(NSObject))]
    #[name = "CMSystemNoticePresenter"]
    struct Presenter;

    // SAFETY: NSObjectProtocol has no requirements beyond being an NSObject.
    unsafe impl NSObjectProtocol for Presenter {}

    // SAFETY: the methods have the signatures the protocol declares for them.
    unsafe impl UNUserNotificationCenterDelegate for Presenter {
        // Shown while the app is in front too: the window may be on another page.
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            handler: &DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::List
                | UNNotificationPresentationOptions::Sound,));
        }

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

impl Presenter {
    fn new() -> Retained<Self> {
        let this = Self::alloc().set_ivars(());
        // SAFETY: NSObject's init on a freshly allocated instance.
        unsafe { msg_send![super(this), init] }
    }
}

/// Has a click on any of the app's notifications run `open`, also one posted before this
/// launch. The delegate goes in at launch for those, as the framework asks.
pub(super) fn open_on_click(open: Opener) {
    if !is_app_bundle() {
        return;
    }
    let _ = OPENER.set(open);
    present(&UNUserNotificationCenter::currentNotificationCenter());
}

/// Posts `note`; `answer`, when given, hears whether it reached Notification Center.
pub(super) fn post(note: SystemNote, answer: Option<Answer>) {
    let reply = Reply::new(answer);
    if !is_app_bundle() {
        tracing::debug!(id = %note.id, "not an app bundle, so no system notification");
        reply.send(false);
        return;
    }
    let center = UNUserNotificationCenter::currentNotificationCenter();
    present(&center);
    let SystemNote { id, title, body } = note;
    let answered = RcBlock::new(move |is_allowed: Bool, _error: *mut NSError| {
        if !is_allowed.as_bool() {
            tracing::info!(id = %id, "notifications are turned off for this app");
            reply.send(false);
            return;
        }
        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(&title));
        content.setBody(&NSString::from_str(&body));
        content.setSound(Some(&UNNotificationSound::defaultSound()));
        let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
            &NSString::from_str(&id),
            &content,
            None,
        );
        let reply = reply.clone();
        let added = RcBlock::new(move |error: *mut NSError| reply.send(error.is_null()));
        UNUserNotificationCenter::currentNotificationCenter()
            .addNotificationRequest_withCompletionHandler(&request, Some(&added));
        tracing::info!(id = %id, "posted a system notification");
    });
    center.requestAuthorizationWithOptions_completionHandler(
        UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
        &answered,
    );
}

/// Makes the presenter the center's delegate, once.
fn present(center: &UNUserNotificationCenter) {
    static PRESENTER: Once = Once::new();
    PRESENTER.call_once(|| {
        let presenter = Presenter::new();
        center.setDelegate(Some(ProtocolObject::from_ref(&*presenter)));
        // The center holds its delegate weakly; this one lives as long as the app.
        let _ = Retained::into_raw(presenter);
    });
}

/// Whether this process runs from an app bundle with an identifier, which the framework needs.
fn is_app_bundle() -> bool {
    let bundle = NSBundle::mainBundle();
    bundle.bundleIdentifier().is_some() && bundle.bundlePath().to_string().ends_with(".app")
}
