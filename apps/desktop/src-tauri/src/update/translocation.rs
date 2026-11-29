//! App Translocation: macOS runs a quarantined app that Finder never moved from a randomized,
//! read-only mount of it. Security.framework says whether a path is such a copy and where its
//! original is; both functions are exported since macOS 10.12, but the SDK ships no header.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::ptr::{self, NonNull};

use objc2_core_foundation::{CFError, CFRetained, CFURL};

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    fn SecTranslocateIsTranslocatedURL(
        path: &CFURL,
        is_translocated: *mut bool,
        error: *mut *mut CFError,
    ) -> u8;
    fn SecTranslocateCreateOriginalPathForURL(
        translocated_path: &CFURL,
        error: *mut *mut CFError,
    ) -> Option<NonNull<CFURL>>;
}

/// What macOS says about a bundle it may run from a translocated copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Translocation {
    /// The path is the bundle itself, or macOS could not tell.
    None,
    /// The path is a translocated copy of this original, when macOS could say where it is.
    Of(Option<PathBuf>),
}

pub(super) fn translocation(bundle: &Path) -> Translocation {
    let Some(url) = CFURL::from_directory_path(bundle) else {
        return Translocation::None;
    };
    let mut is_translocated = false;
    // SAFETY: `url` is a live CFURL for the whole call, `is_translocated` a live bool, and a
    // null error pointer asks for no error object.
    let answered =
        unsafe { SecTranslocateIsTranslocatedURL(&url, &mut is_translocated, ptr::null_mut()) };
    if answered == 0 || !is_translocated {
        return Translocation::None;
    }
    // SAFETY: as above; the URL returned follows the Create rule, so this side owns it.
    let original = unsafe { SecTranslocateCreateOriginalPathForURL(&url, ptr::null_mut()) }
        // SAFETY: a +1 reference from a Create function, released once by `CFRetained`.
        .map(|raw| unsafe { CFRetained::from_raw(raw) })
        .and_then(|original| original.to_file_path());
    Translocation::Of(original)
}

#[cfg(test)]
#[path = "translocation_tests.rs"]
mod tests;
