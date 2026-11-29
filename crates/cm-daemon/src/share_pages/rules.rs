//! What a page may hold, the same as the share server checks (backend `docs/api.md`, share
//! pages): the limits, which file names and types are allowed, and how their content is
//! checked. Everything that refuses a file before it is uploaded asks here.

const MIB: u64 = 1024 * 1024;

/// Files in one page.
pub(crate) const MAX_FILES: usize = 200;
pub(crate) const MAX_FILE_BYTES: u64 = 10 * MIB;
/// All of a page's files together, before packing.
pub(crate) const MAX_PAGE_BYTES: u64 = 20 * MIB;
/// The packed zip the server takes.
pub(crate) const MAX_BUNDLE_BYTES: u64 = 21 * MIB;
pub(crate) const MAX_PATH_CHARS: usize = 255;
/// Folders and the file's own name together.
pub(crate) const MAX_DEPTH: usize = 8;
const MAX_SEGMENT_CHARS: usize = 100;
/// Entries a folder walk looks at, skipped ones included, so a huge tree is refused quickly.
pub(crate) const MAX_ENTRIES: usize = 4096;
/// A whole document given inline instead of a path.
pub(crate) const MAX_INLINE_HTML: usize = 512 * 1024;
pub(crate) const MAX_TITLE: usize = 120;
/// The page every link opens.
pub(crate) const ENTRY: &str = "index.html";
/// The longest expiry asked for; the server takes up to ten years.
pub(crate) const MAX_EXPIRY_HOURS: i64 = 10 * 365 * 24;

/// Why a file is refused; the server's own `reason` names where they match.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// Its extension is not one a page may use.
    Type,
    /// Its path breaks the naming rules.
    Name,
    /// Larger than one file may be.
    Size,
    /// A text file that is not UTF-8.
    Encoding,
    /// A picture, font or wasm file whose bytes are not what its extension says.
    Content,
    /// A symbolic link.
    Link,
    /// A pipe, socket or device.
    Special,
    /// Two paths that differ only in case.
    Duplicate,
}

impl Reason {
    /// The server's `reason` for it.
    pub(crate) fn from_server(reason: &str) -> Option<Self> {
        Some(match reason {
            "type" => Self::Type,
            "name" => Self::Name,
            "size" => Self::Size,
            "encoding" => Self::Encoding,
            "content" => Self::Content,
            "link" => Self::Link,
            "duplicate" => Self::Duplicate,
            _ => return None,
        })
    }
}

/// How a file's bytes are checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    Nothing,
    Utf8,
    /// Starts with one of these, at the given offset.
    Magic(&'static [(usize, &'static [u8])]),
    /// `RIFF`, a size, then `WEBP`.
    Webp,
    /// An ISO-BMFF `ftyp` box naming an AVIF brand, major or compatible.
    Avif,
}

/// A type a page may hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileType {
    pub(crate) extension: &'static str,
    /// Already compressed: stored in the zip as it is.
    pub(crate) is_compressed: bool,
    check: Check,
}

const PNG: Check = Check::Magic(&[(0, b"\x89PNG\r\n\x1a\n")]);
const JPEG: Check = Check::Magic(&[(0, b"\xff\xd8\xff")]);
const GIF: Check = Check::Magic(&[(0, b"GIF87a"), (0, b"GIF89a")]);
const ICO: Check = Check::Magic(&[(0, b"\x00\x00\x01\x00")]);
const WOFF: Check = Check::Magic(&[(0, b"wOFF")]);
const WOFF2: Check = Check::Magic(&[(0, b"wOF2")]);
const WASM: Check = Check::Magic(&[(0, b"\x00asm")]);

const fn kind(extension: &'static str, is_compressed: bool, check: Check) -> FileType {
    FileType {
        extension,
        is_compressed,
        check,
    }
}

/// Every type a page may hold, by lowercase extension.
const TYPES: [FileType; 30] = [
    kind("html", false, Check::Utf8),
    kind("htm", false, Check::Utf8),
    kind("css", false, Check::Utf8),
    kind("js", false, Check::Utf8),
    kind("mjs", false, Check::Utf8),
    kind("json", false, Check::Utf8),
    kind("map", false, Check::Utf8),
    kind("txt", false, Check::Utf8),
    kind("md", false, Check::Utf8),
    kind("csv", false, Check::Utf8),
    kind("svg", false, Check::Nothing),
    kind("png", true, PNG),
    kind("jpg", true, JPEG),
    kind("jpeg", true, JPEG),
    kind("gif", true, GIF),
    kind("webp", true, Check::Webp),
    kind("avif", true, Check::Avif),
    kind("ico", false, ICO),
    kind("woff", true, WOFF),
    kind("woff2", true, WOFF2),
    kind("ttf", false, Check::Nothing),
    kind("otf", false, Check::Nothing),
    kind("mp3", true, Check::Nothing),
    kind("wav", false, Check::Nothing),
    kind("ogg", true, Check::Nothing),
    kind("mp4", true, Check::Nothing),
    kind("webm", true, Check::Nothing),
    kind("wasm", false, WASM),
    kind("glb", false, Check::Nothing),
    kind("gltf", false, Check::Nothing),
];

/// The allowed extensions, as a message lists them.
pub(crate) fn allowed_types() -> String {
    TYPES
        .iter()
        .map(|kind| kind.extension)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The type of the file at `path`, when a page may hold it.
pub(crate) fn file_type(path: &str) -> Option<FileType> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let (_, extension) = name.rsplit_once('.')?;
    let extension = extension.to_ascii_lowercase();
    TYPES
        .iter()
        .copied()
        .find(|kind| kind.extension == extension)
}

/// Whether `path` (relative, `/`-separated) follows the naming rules.
pub(crate) fn is_valid_path(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    path.chars().count() <= MAX_PATH_CHARS
        && segments.len() <= MAX_DEPTH
        && segments.iter().all(|segment| is_valid_segment(segment))
}

fn is_valid_segment(segment: &str) -> bool {
    let mut bytes = segment.bytes();
    segment.len() <= MAX_SEGMENT_CHARS
        && bytes
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Checks one file: its name, type, size and content.
pub(crate) fn check(path: &str, bytes: &[u8]) -> Result<FileType, Reason> {
    if !is_valid_path(path) {
        return Err(Reason::Name);
    }
    let kind = file_type(path).ok_or(Reason::Type)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(Reason::Size);
    }
    match kind.check {
        Check::Nothing => {}
        Check::Utf8 => {
            std::str::from_utf8(bytes).map_err(|_| Reason::Encoding)?;
        }
        Check::Magic(signatures) => {
            let matches = signatures.iter().any(|(offset, magic)| {
                bytes
                    .get(*offset..offset + magic.len())
                    .is_some_and(|found| found == *magic)
            });
            if !matches {
                return Err(Reason::Content);
            }
        }
        Check::Webp => {
            if !(bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")) {
                return Err(Reason::Content);
            }
        }
        Check::Avif => {
            if !is_avif(bytes) {
                return Err(Reason::Content);
            }
        }
    }
    Ok(kind)
}

/// The server's own check: at least 16 bytes, an `ftyp` box whose major brand, or a compatible
/// brand within the box's first 256 bytes, is `avif` or `avis`.
fn is_avif(bytes: &[u8]) -> bool {
    if bytes.len() < 16 || &bytes[4..8] != b"ftyp" {
        return false;
    }
    let declared = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let end = usize::try_from(declared)
        .unwrap_or(usize::MAX)
        .clamp(16, bytes.len().min(256));
    let brand = |at: usize| bytes.get(at..at + 4);
    let avif = |found: Option<&[u8]>| matches!(found, Some(b"avif" | b"avis"));
    avif(brand(8)) || (16..end).step_by(4).any(|at| avif(brand(at)))
}

/// Characters a one-line name may not hold, exactly as the server refuses them: controls, and
/// the invisible separators and direction marks that make text read differently from what it is.
pub(crate) fn is_hidden_character(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}'
        )
}

/// A one-line name the server takes: trimmed, 1 to `max` characters, nothing hidden.
pub(crate) fn is_display_text(text: &str, max: usize) -> bool {
    let length = text.chars().count();
    text.trim() == text && (1..=max).contains(&length) && !text.chars().any(is_hidden_character)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_follow_the_servers_rules() {
        for good in [
            "index.html",
            "assets/app-3f2a.js",
            "img/Logo_2x.PNG",
            "a/b/c/d/e/f/g/h.css",
            "v1.2/data.json",
        ] {
            assert!(is_valid_path(good), "{good}");
        }
        for bad in [
            "",
            ".hidden.css",
            "assets/.env",
            "../index.html",
            "a/../b.css",
            "a//b.css",
            "/index.html",
            "my page.html",
            "-dash.css",
            "_under.css",
            "a/b/c/d/e/f/g/h/i.css",
            "ünï.html",
            "a\\b.css",
        ] {
            assert!(!is_valid_path(bad), "{bad}");
        }
        assert!(is_valid_path(&format!("{}.js", "a".repeat(97))));
        assert!(!is_valid_path(&format!("{}.js", "a".repeat(98))));
        let long = vec!["a".repeat(60); 4].join("/") + "/x.js";
        assert!(long.len() <= MAX_PATH_CHARS);
        assert!(is_valid_path(&long));
        let longer = vec!["a".repeat(62); 4].join("/") + "/x.js";
        assert!(!is_valid_path(&longer));
    }

    #[test]
    fn only_listed_types_are_taken_whatever_their_case() {
        assert_eq!(file_type("INDEX.HTML").unwrap().extension, "html");
        assert_eq!(file_type("a/b.min.js").unwrap().extension, "js");
        assert!(file_type("a/b.Woff2").unwrap().is_compressed);
        for refused in ["run.sh", "app.php", "README", "a.exe", "x.html.bak", "a/b"] {
            assert!(file_type(refused).is_none(), "{refused}");
            assert_eq!(check(refused, b"x"), Err(Reason::Type));
        }
        let listed = allowed_types();
        assert!(listed.starts_with("html, htm, css, js"));
        assert!(listed.ends_with("glb, gltf"));
    }

    #[test]
    fn text_must_be_utf8_and_pictures_what_they_say() {
        assert!(check("index.html", "<p>你好</p>".as_bytes()).is_ok());
        assert_eq!(check("data.csv", b"a,\xff\xfe"), Err(Reason::Encoding));
        assert!(check("pic.png", b"\x89PNG\r\n\x1a\nrest").is_ok());
        assert_eq!(check("pic.png", b"GIF89a....."), Err(Reason::Content));
        assert_eq!(check("pic.png", b""), Err(Reason::Content));
        assert!(check("photo.JPG", b"\xff\xd8\xff\xe0").is_ok());
        assert!(check("anim.gif", b"GIF87a").is_ok());
        assert!(check("pic.webp", b"RIFF\x10\0\0\0WEBPVP8 ").is_ok());
        assert_eq!(
            check("pic.webp", b"RIFF\x10\0\0\0WAVE"),
            Err(Reason::Content)
        );
        assert_eq!(
            check("pic.webp", b"RIFX\x10\0\0\0WEBP"),
            Err(Reason::Content)
        );
        assert!(check("scene.gltf", b"\xff not checked").is_ok());
        assert!(check("pic.avif", b"\0\0\0\x14ftypavif\0\0\0\0mif1").is_ok());
        assert!(check("pic.avif", b"\0\0\0\x18ftypmif1\0\0\0\0miafavis").is_ok());
        assert_eq!(
            check("pic.avif", b"\0\0\0\x14ftypisom\0\0\0\0mp41"),
            Err(Reason::Content)
        );
        assert_eq!(check("pic.avif", b"\0\0\0\x14ftyp"), Err(Reason::Content));
        assert!(check("favicon.ico", b"\0\0\x01\0\x01\0").is_ok());
        assert!(check("f.woff2", b"wOF2....").is_ok());
        assert_eq!(check("f.woff", b"wOF2...."), Err(Reason::Content));
        assert!(check("m.wasm", b"\0asm\x01\0\0\0").is_ok());
        assert!(check("font.ttf", b"anything").is_ok());
        assert!(check("logo.svg", b"<svg/>").is_ok());
    }

    #[test]
    fn avif_brands_are_looked_for_where_the_server_looks() {
        // At least 16 bytes, even with the major brand.
        assert_eq!(check("a.avif", b"\0\0\0\x0cftypavif"), Err(Reason::Content));
        assert!(check("a.avif", b"\0\0\0\x10ftypavif\0\0\0\0").is_ok());
        // A compatible brand counts within the first 256 bytes only.
        let mut late = b"\0\0\x01\x2cftypmif1\0\0\0\0".to_vec();
        late.resize(260, b'x');
        late.extend_from_slice(b"avis");
        late.resize(300, b'x');
        assert_eq!(check("a.avif", &late), Err(Reason::Content));
        late[252..256].copy_from_slice(b"avis");
        assert!(check("a.avif", &late).is_ok());
        // A brand starting inside the declared box is read whole.
        assert!(check("a.avif", b"\0\0\0\x12ftypmif1\0\0\0\0avis").is_ok());
        assert_eq!(
            check("a.avif", b"\0\0\0\x10ftypmif1\0\0\0\0avis"),
            Err(Reason::Content)
        );
    }

    #[test]
    fn hidden_characters_are_the_servers() {
        let hidden = [
            '\u{200b}'..='\u{200f}',
            '\u{2028}'..='\u{202e}',
            '\u{2060}'..='\u{2069}',
            '\u{feff}'..='\u{feff}',
        ];
        for c in hidden.into_iter().flatten() {
            assert!(is_hidden_character(c), "{:04x}", u32::from(c));
        }
        for c in ['\n', '\t', '\u{7f}', '\u{85}'] {
            assert!(is_hidden_character(c), "{:04x}", u32::from(c));
        }
        // Next to them, and the Arabic letter mark the server lets through.
        for c in [
            '\u{200a}', '\u{2010}', '\u{2027}', '\u{202f}', '\u{205f}', '\u{206a}', '\u{fefe}',
            'é', '你', '\u{061c}',
        ] {
            assert!(!is_hidden_character(c), "{:04x}", u32::from(c));
        }
        assert!(is_display_text("Work", 64));
        for refused in ["", " Work", "Work\u{2028}", "a\u{2065}b"] {
            assert!(!is_display_text(refused, 64), "{refused:?}");
        }
        assert!(is_display_text(&"a".repeat(64), 64));
        assert!(!is_display_text(&"a".repeat(65), 64));
    }

    #[test]
    fn a_file_may_be_ten_megabytes() {
        let limit = usize::try_from(MAX_FILE_BYTES).unwrap();
        assert!(check("big.txt", &vec![b'a'; limit]).is_ok());
        assert_eq!(check("big.txt", &vec![b'a'; limit + 1]), Err(Reason::Size));
        assert_eq!(check("bad name.txt", b"a"), Err(Reason::Name));
    }

    #[test]
    fn server_reasons_read_back() {
        for (text, reason) in [
            ("type", Reason::Type),
            ("name", Reason::Name),
            ("size", Reason::Size),
            ("encoding", Reason::Encoding),
            ("content", Reason::Content),
            ("link", Reason::Link),
            ("duplicate", Reason::Duplicate),
        ] {
            assert_eq!(Reason::from_server(text), Some(reason));
        }
        assert_eq!(Reason::from_server("entry"), None);
    }
}
