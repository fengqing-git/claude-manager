//! System accessibility settings the page can't read for itself.

/// Whether VoiceOver is on, so the interface can suggest screen reader support in terminals.
#[cfg(target_os = "macos")]
pub(crate) fn is_voice_over_running() -> bool {
    objc2_app_kit::NSWorkspace::sharedWorkspace().isVoiceOverEnabled()
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn is_voice_over_running() -> bool {
    false
}
