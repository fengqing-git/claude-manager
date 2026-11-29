//! `/proc/self/mountinfo` parsing (see proc(5)).

use crate::error::GuestError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    /// Path inside the mounted file system (`/key` for a bind of one share).
    pub root: String,
    pub mount_point: String,
    pub is_read_only: bool,
    pub fs_type: String,
    pub source: String,
}

pub fn parse(text: &str) -> Result<Vec<MountEntry>, GuestError> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(parse_line)
        .collect()
}

fn parse_line(line: &str) -> Result<MountEntry, GuestError> {
    let invalid = || GuestError::invalid("mountinfo line", line);
    let (before, after) = line.split_once(" - ").ok_or_else(invalid)?;
    let fields: Vec<&str> = before.split(' ').collect();
    let [_id, _parent, _device, root, mount_point, options, ..] = fields.as_slice() else {
        return Err(invalid());
    };
    let mut tail = after.split(' ');
    let fs_type = tail.next().ok_or_else(invalid)?;
    let source = tail.next().ok_or_else(invalid)?;
    Ok(MountEntry {
        root: unescape(root),
        mount_point: unescape(mount_point),
        is_read_only: options.split(',').any(|option| option == "ro"),
        fs_type: fs_type.to_owned(),
        source: unescape(source),
    })
}

/// The kernel escapes space, tab, newline and backslash as `\ooo`.
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = bytes
            .get(index + 1..index + 4)
            .filter(|digits| {
                bytes[index] == b'\\' && digits.iter().all(|digit| (b'0'..=b'7').contains(digit))
            })
            .and_then(|digits| u8::from_str_radix(std::str::from_utf8(digits).ok()?, 8).ok());
        match escaped {
            Some(byte) => {
                output.push(byte);
                index += 4;
            }
            None => {
                output.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&output).into_owned()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    const SAMPLE: &str = "\
22 1 254:1 / / rw,relatime shared:1 - ext4 /dev/vda1 rw,discard,errors=remount-ro
61 22 0:52 / /mnt/cm rw,relatime shared:30 - virtiofs cm rw
62 22 0:52 /proj /Users/me/my\\040project rw,relatime shared:30 - virtiofs cm rw
63 22 0:52 /docs /Users/me/docs ro,relatime shared:30 - virtiofs cm rw
";

    #[test]
    fn parses_binds_of_the_share_root() {
        let entries = parse(SAMPLE).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(
            entries[2],
            MountEntry {
                root: "/proj".into(),
                mount_point: "/Users/me/my project".into(),
                is_read_only: false,
                fs_type: "virtiofs".into(),
                source: "cm".into(),
            }
        );
        assert!(entries[3].is_read_only);
    }

    #[test]
    fn decodes_octal_escapes() {
        assert_eq!(unescape(r"a\040b\011c\012d\134e"), "a b\tc\nd\\e");
        assert_eq!(unescape(r"trailing\04"), r"trailing\04");
        assert_eq!(unescape("中文"), "中文");
    }

    #[test]
    fn rejects_truncated_lines() {
        assert!(parse("22 1 254:1 / /").is_err());
    }
}
