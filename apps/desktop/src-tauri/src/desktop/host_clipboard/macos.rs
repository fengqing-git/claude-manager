//! Files copied in Finder: each pasteboard item's `public.file-url`. Finder writes file
//! reference URLs (`file:///.file/id=…`), which only the system turns into a path.

use std::path::PathBuf;

use objc2_app_kit::NSPasteboard;
use objc2_foundation::{NSString, NSURL};

pub(super) fn file_paths(most: usize) -> Vec<PathBuf> {
    objc2::rc::autoreleasepool(|_| {
        let pasteboard = NSPasteboard::generalPasteboard();
        let Some(items) = pasteboard.pasteboardItems() else {
            return Vec::new();
        };
        let file_url = NSString::from_str("public.file-url");
        items
            .iter()
            .filter_map(|item| item.stringForType(&file_url))
            .filter_map(|url| path_of(&url))
            .take(most)
            .collect()
    })
}

/// The path a `file:` URL names, a file reference URL included.
fn path_of(url: &NSString) -> Option<PathBuf> {
    let url = NSURL::URLWithString(url).filter(|url| url.isFileURL())?;
    let path = url.filePathURL()?.path()?;
    Some(PathBuf::from(path.to_string()))
}

#[cfg(test)]
mod tests {
    use objc2::rc::Retained;

    use super::*;

    fn url_string(url: &NSURL) -> Retained<NSString> {
        url.absoluteString().expect("a file URL has a string")
    }

    #[test]
    fn resolves_finder_file_reference_urls() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("微信圖片 1.png");
        std::fs::write(&file, b"png").unwrap();
        let file = file.canonicalize().unwrap();
        let plain = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        let reference = plain
            .fileReferenceURL()
            .expect("an existing file has a reference");
        let reference = url_string(&reference);
        assert!(reference.to_string().starts_with("file:///.file/id="));
        assert_eq!(path_of(&reference), Some(file.clone()));
        assert_eq!(path_of(&url_string(&plain)), Some(file));
    }

    #[test]
    fn leaves_out_urls_that_are_not_files() {
        assert_eq!(
            path_of(&NSString::from_str("https://example.com/a.png")),
            None
        );
        assert_eq!(path_of(&NSString::from_str("not a url")), None);
    }
}
