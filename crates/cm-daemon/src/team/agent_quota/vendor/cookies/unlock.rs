//! Where a Chromium browser's cookie key comes from: the macOS keychain's "Safe Storage" item
//! (macOS asks the user, once per browser) or the profile's `Local State` unwrapped by DPAPI on
//! Windows. Tests stand in for both, so no test can reach the keychain.

#[cfg(any(target_os = "macos", test))]
use std::sync::atomic::{AtomicBool, Ordering};

use zeroize::Zeroizing;

use super::chromium::Chromium;

/// The key of a browser's `v10`/`v11` values.
pub(in super::super) enum CookieKey {
    /// macOS: AES-128-CBC.
    #[cfg(any(not(windows), test))]
    Cbc(Zeroizing<[u8; 16]>),
    /// Windows: AES-256-GCM.
    #[cfg(any(windows, test))]
    Gcm(Zeroizing<[u8; 32]>),
}

/// Gives the browsers' cookie keys; `None` when there is none or the user refused.
pub(in super::super) trait Unlock: Send {
    fn key(&self, browser: &Chromium) -> Option<CookieKey>;
}

/// The system's: the keychain on macOS, one read at a time; DPAPI on Windows; in tests, nothing.
pub(in super::super) fn system() -> Box<dyn Unlock> {
    #[cfg(all(target_os = "macos", not(test)))]
    let unlock = OneAtATime {
        inner: super::keychain::Keychain,
        gate: &KEYCHAIN,
    };
    #[cfg(all(windows, not(test)))]
    let unlock = super::dpapi::Dpapi;
    #[cfg(any(test, not(any(target_os = "macos", windows))))]
    let unlock = Refuse;
    Box::new(unlock)
}

/// A keychain read under way, in the whole daemon.
#[cfg(all(target_os = "macos", not(test)))]
static KEYCHAIN: AtomicBool = AtomicBool::new(false);

/// Asks `inner` only while no other ask through `gate` waits: a keychain prompt nobody answers
/// (or a locked screen) holds its thread until then, and another would only pile a second
/// prompt behind it. Meanwhile there is no key.
#[cfg(any(target_os = "macos", test))]
pub(super) struct OneAtATime<U> {
    pub(super) inner: U,
    pub(super) gate: &'static AtomicBool,
}

#[cfg(any(target_os = "macos", test))]
impl<U: Unlock> Unlock for OneAtATime<U> {
    fn key(&self, browser: &Chromium) -> Option<CookieKey> {
        if self.gate.swap(true, Ordering::AcqRel) {
            tracing::debug!(
                browser = browser.name,
                "a browser key is still being asked for; not asking again"
            );
            return None;
        }
        let _open = Open(self.gate);
        self.inner.key(browser)
    }
}

/// Opens the gate again however the ask ends.
#[cfg(any(target_os = "macos", test))]
struct Open(&'static AtomicBool);

#[cfg(any(target_os = "macos", test))]
impl Drop for Open {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[cfg(any(test, not(any(target_os = "macos", windows))))]
struct Refuse;

#[cfg(any(test, not(any(target_os = "macos", windows))))]
impl Unlock for Refuse {
    fn key(&self, _browser: &Chromium) -> Option<CookieKey> {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    use super::*;

    /// Waits for its answer on a channel, as the keychain waits for the user.
    struct Prompt(Mutex<mpsc::Receiver<()>>);

    impl Unlock for Prompt {
        fn key(&self, _browser: &Chromium) -> Option<CookieKey> {
            self.0.lock().unwrap().recv().ok()?;
            Some(CookieKey::Cbc(Zeroizing::new([7; 16])))
        }
    }

    fn chrome() -> Chromium {
        Chromium {
            name: "Chrome",
            user_data: PathBuf::from("/nowhere"),
        }
    }

    #[test]
    fn only_one_key_is_asked_for_at_a_time() {
        static GATE: AtomicBool = AtomicBool::new(false);
        let (answer, waiting) = mpsc::channel();
        let unlock = Arc::new(OneAtATime {
            inner: Prompt(Mutex::new(waiting)),
            gate: &GATE,
        });
        let first = {
            let unlock = Arc::clone(&unlock);
            std::thread::spawn(move || unlock.key(&chrome()).is_some())
        };
        while !GATE.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        assert!(
            unlock.key(&chrome()).is_none(),
            "no second prompt while the first waits"
        );
        answer.send(()).unwrap();
        assert!(first.join().unwrap(), "the first gets its answer");
        answer.send(()).unwrap();
        assert!(unlock.key(&chrome()).is_some(), "the next may ask");
    }
}
