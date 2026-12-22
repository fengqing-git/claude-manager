//! The sound of a new card, when the person wants one (`notices.sound`): one the system has.
//! On the main thread.

pub(super) use self::system::play;

#[cfg(target_os = "macos")]
mod system {
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSString;

    pub(crate) fn play() {
        if let Some(sound) = NSSound::soundNamed(&NSString::from_str("Glass")) {
            sound.play();
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod system {
    use windows_sys::Win32::Media::Audio::{PlaySoundW, SND_ALIAS, SND_ASYNC, SND_NODEFAULT};
    use windows_sys::w;

    /// The one the person chose for notifications in Windows, which may be none.
    pub(crate) fn play() {
        // SAFETY: a constant name; the sound plays on by itself.
        unsafe {
            PlaySoundW(
                w!("Notification.Default"),
                std::ptr::null_mut(),
                SND_ALIAS | SND_ASYNC | SND_NODEFAULT,
            );
        }
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod system {
    pub(crate) fn play() {}
}
