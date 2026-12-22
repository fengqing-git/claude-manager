//! macOS: whether the app Launch Services opens a file with is a web browser. Nothing is
//! started.

use std::path::Path;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSString, NSURL};

/// The person may have chosen an app for this file alone.
pub(super) fn opens_in_browser(file: &Path) -> bool {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .URLForApplicationToOpenURL(&url(file))
            .is_some_and(|app| is_browser(&app))
    })
}

/// It takes web links and opens HTML documents. Other apps do one of the two: a media player
/// takes links, an editor opens HTML.
fn is_browser(app: &NSURL) -> bool {
    let info = NSBundle::bundleWithURL(app).and_then(|bundle| bundle.infoDictionary());
    info.is_some_and(|info| {
        let documents = "CFBundleDocumentTypes";
        declares(&info, "CFBundleURLTypes", "CFBundleURLSchemes", "https")
            && (declares(&info, documents, "LSItemContentTypes", "public.html")
                || declares(&info, documents, "CFBundleTypeExtensions", "html"))
    })
}

/// Whether one of the `kinds` an `Info.plist` lists has `wanted` under `key`.
fn declares(
    info: &NSDictionary<NSString, AnyObject>,
    kinds: &str,
    key: &str,
    wanted: &str,
) -> bool {
    let list = |value: Option<Retained<AnyObject>>| {
        value
            .and_then(|value| value.downcast::<NSArray>().ok())
            .map(|array| array.to_vec())
            .unwrap_or_default()
    };
    list(info.objectForKey(&NSString::from_str(kinds)))
        .into_iter()
        .filter_map(|kind| kind.downcast::<NSDictionary>().ok())
        .flat_map(|kind| list(kind.objectForKey(&NSString::from_str(key))))
        .filter_map(|name| name.downcast::<NSString>().ok())
        .any(|name| name.to_string().eq_ignore_ascii_case(wanted))
}

fn url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_browser_from_an_app_that_only_opens_pages() {
        for (app, is_one) in [
            ("/Applications/Safari.app", true),
            ("/System/Applications/TextEdit.app", false),
            ("/System/Applications/Preview.app", false),
            ("/no/such.app", false),
        ] {
            assert_eq!(is_browser(&url(Path::new(app))), is_one, "{app}");
        }
    }
}
