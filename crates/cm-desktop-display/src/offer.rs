//! What a paste or a drop offers the app: each kind of data under the names Linux apps look
//! for, and files as a URI list.

use std::sync::Arc;

pub(crate) const TEXT: &str = "text/plain;charset=utf-8";
const TEXT_ALIASES: [&str; 4] = ["UTF8_STRING", "text/plain", "TEXT", "STRING"];
pub(crate) const URI_LIST: &str = "text/uri-list";
/// GTK and Chromium also look for files copied in GNOME's file manager under this name.
pub(crate) const GNOME_FILES: &str = "x-special/gnome-copied-files";

/// Data by type, in the order offered.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct Offer {
    entries: Vec<(String, Arc<[u8]>)>,
}

impl Offer {
    pub fn text(text: &str) -> Self {
        Self::build(vec![(TEXT.to_owned(), text.as_bytes().to_vec())], &[])
    }

    /// `items` are (type, bytes) from this computer; `paths` are files Linux can open.
    pub fn build(items: Vec<(String, Vec<u8>)>, paths: &[String]) -> Self {
        let mut offer = Self::default();
        for (mime, bytes) in items {
            let bytes: Arc<[u8]> = Arc::from(bytes);
            if mime == TEXT {
                for alias in TEXT_ALIASES {
                    offer.push(alias, Arc::clone(&bytes));
                }
            }
            offer.push(&mime, bytes);
        }
        if !paths.is_empty() {
            offer.push(URI_LIST, Arc::from(uri_list(paths).into_bytes()));
            offer.push(
                GNOME_FILES,
                Arc::from(gnome_copied_files(paths).into_bytes()),
            );
        }
        // The text kinds first: what plain-text readers ask for comes before the aliases.
        offer.entries.sort_by_key(|(mime, _)| mime != TEXT);
        offer
    }

    fn push(&mut self, mime: &str, bytes: Arc<[u8]>) {
        if self.get(mime).is_none() {
            self.entries.push((mime.to_owned(), bytes));
        }
    }

    pub fn mimes(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(mime, _)| mime.as_str())
    }

    pub fn get(&self, mime: &str) -> Option<Arc<[u8]>> {
        self.entries
            .iter()
            .find(|(offered, _)| offered == mime)
            .map(|(_, bytes)| Arc::clone(bytes))
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A `file://` URI with everything but unreserved characters and `/` percent-encoded.
pub(crate) fn file_uri(path: &str) -> String {
    let mut uri = String::from("file://");
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'/') {
            uri.push(char::from(byte));
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// `text/uri-list`: one URI per line, CRLF-terminated.
pub(crate) fn uri_list(paths: &[String]) -> String {
    paths
        .iter()
        .map(|path| format!("{}\r\n", file_uri(path)))
        .collect()
}

/// GNOME's `copy` followed by one URI per line.
pub(crate) fn gnome_copied_files(paths: &[String]) -> String {
    let mut text = String::from("copy");
    for path in paths {
        text.push('\n');
        text.push_str(&file_uri(path));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_paths_as_file_uris() {
        assert_eq!(
            file_uri("/Users/me/專案 a/b#1.png"),
            "file:///Users/me/%E5%B0%88%E6%A1%88%20a/b%231.png"
        );
    }

    #[test]
    fn offers_text_under_every_name_plain_text_readers_ask_for() {
        let offer = Offer::text("hi");
        let mimes: Vec<&str> = offer.mimes().collect();
        assert_eq!(mimes[0], TEXT);
        for alias in TEXT_ALIASES {
            assert_eq!(offer.get(alias).as_deref(), Some(&b"hi"[..]));
        }
        assert!(offer.get("image/png").is_none());
    }

    #[test]
    fn offers_images_and_files() {
        let offer = Offer::build(
            vec![("image/png".to_owned(), vec![1, 2, 3])],
            &["/a b.txt".to_owned(), "/c".to_owned()],
        );
        assert_eq!(offer.get("image/png").as_deref(), Some(&[1u8, 2, 3][..]));
        assert_eq!(
            offer.get(URI_LIST).as_deref(),
            Some(&b"file:///a%20b.txt\r\nfile:///c\r\n"[..])
        );
        assert_eq!(
            offer.get(GNOME_FILES).as_deref(),
            Some(&b"copy\nfile:///a%20b.txt\nfile:///c"[..])
        );
        assert!(offer.get(TEXT).is_none());
    }

    #[test]
    fn an_offer_without_items_or_files_is_empty() {
        assert!(Offer::build(Vec::new(), &[]).is_empty());
    }
}
