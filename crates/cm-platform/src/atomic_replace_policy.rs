use std::io;

const MAX_NAME_UNITS: usize = 255;
const MAX_PATH_UNITS: usize = 32767;

#[derive(PartialEq, Eq)]
struct FilePath<'a> {
    drive: u8,
    components: Vec<&'a str>,
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "invalid same-directory replacement",
    )
}

fn basename(name: &str) -> io::Result<()> {
    if name.is_empty()
        || name.encode_utf16().count() > MAX_NAME_UNITS
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| {
            c.is_control() || matches!(c, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*')
        })
    {
        return Err(invalid());
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end_matches(' ');
    let stem = stem.to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix).is_some_and(|suffix| {
            matches!(
                suffix,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    }) {
        return Err(invalid());
    }
    Ok(())
}

fn file_path(path: &str) -> io::Result<FilePath<'_>> {
    if path.encode_utf16().count() > MAX_PATH_UNITS {
        return Err(invalid());
    }
    let path = if let Some(path) = path.strip_prefix(r"\\?\") {
        if path.contains('/') {
            return Err(invalid());
        }
        path
    } else {
        path
    };
    let bytes = path.as_bytes();
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !matches!(bytes[2], b'/' | b'\\')
    {
        return Err(invalid());
    }
    let components: Vec<_> = path[3..].split(['/', '\\']).collect();
    for component in &components {
        basename(component)?;
    }
    Ok(FilePath {
        drive: bytes[0].to_ascii_uppercase(),
        components,
    })
}

pub(crate) fn target_name(source: &str, destination: &str) -> io::Result<Vec<u16>> {
    let source = file_path(source)?;
    let destination = file_path(destination)?;
    let (source_name, source_parent) = source.components.split_last().ok_or_else(invalid)?;
    let (destination_name, destination_parent) =
        destination.components.split_last().ok_or_else(invalid)?;
    if source.drive != destination.drive
        || source_parent != destination_parent
        || source_name.eq_ignore_ascii_case(destination_name)
    {
        return Err(invalid());
    }
    Ok(destination_name.encode_utf16().collect())
}

pub(crate) fn same_source(expected: &str, opened: &str) -> io::Result<bool> {
    Ok(file_path(expected)? == file_path(opened)?)
}

pub(crate) fn buffer_length(header: usize, units: usize) -> io::Result<(u32, u32)> {
    if !(1..=MAX_NAME_UNITS).contains(&units) {
        return Err(invalid());
    }
    let bytes = units.checked_mul(size_of::<u16>()).ok_or_else(invalid)?;
    let total = header.checked_add(bytes).ok_or_else(invalid)?;
    Ok((
        u32::try_from(bytes).map_err(|_| invalid())?,
        u32::try_from(total).map_err(|_| invalid())?,
    ))
}

pub(crate) fn rename_result(status: i32, map_error: impl FnOnce(i32) -> u32) -> io::Result<()> {
    if status == 0 {
        Ok(())
    } else if status < 0 {
        Err(io::Error::from_raw_os_error(map_error(status) as i32))
    } else {
        Err(io::Error::other("unexpected synchronous rename status"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_replaces_a_different_basename_in_the_same_directory() {
        let name = target_name(r"C:\data\instance.json.tmp", r"C:\data\instance.json").unwrap();
        assert_eq!(String::from_utf16(&name).unwrap(), "instance.json");
        assert_eq!(
            target_name(r"\\?\C:\data\instance.json.tmp", "c:/data/instance.json").unwrap(),
            name
        );
        for destination in [
            r"D:\data\instance.json",
            r"C:\other\instance.json",
            r"C:\Data\instance.json",
            r"C:\data\instance.json.tmp",
            r"C:\data\INSTANCE.JSON.TMP",
            r"C:\data\..\instance.json",
            r"C:\data\.\instance.json",
            r"C:\data\\instance.json",
        ] {
            assert!(
                target_name(r"C:\data\instance.json.tmp", destination).is_err(),
                "{destination}"
            );
        }
    }

    #[test]
    fn rejects_devices_streams_traversal_controls_and_ambiguous_names() {
        for name in [
            "", ".", "..", "a/b", r"a\b", "a:b", "a\0b", "a\nb", "a?b", "a*b", "a|b", "a<b", "a>b",
            "a\"b", "file.", "file ", "CON", "con.txt", "CON .txt", "PRN", "aux", "NUL", "CLOCK$",
            "CONIN$", "CONOUT$", "COM1.txt", "LPT9", "COM¹", "LPT²",
        ] {
            assert!(basename(name).is_err(), "{name:?}");
            assert!(target_name(r"C:\data\temporary", &format!(r"C:\data\{name}")).is_err());
        }
        for path in [
            r"instance.json",
            r"C:instance.json",
            r"\data\instance.json",
            r"\\host\share\instance.json",
            r"\\.\C:\data\instance.json",
            r"\\?\GLOBALROOT\Device\instance.json",
            r"\\?\UNC\host\share\instance.json",
            "\\\\?\\C:/data/instance.json",
        ] {
            assert!(target_name(r"C:\data\temporary", path).is_err(), "{path}");
        }
    }

    #[test]
    fn bounds_utf16_names_and_canonical_source_spelling() {
        let name = format!("{}😀", "a".repeat(253));
        assert_eq!(
            target_name(r"C:\data\temporary", &format!(r"C:\data\{name}"))
                .unwrap()
                .len(),
            255
        );
        assert!(basename(&format!("{name}x")).is_err());
        assert!(same_source("c:/data/temporary", r"\\?\C:\data\temporary").unwrap());
        assert!(!same_source(r"C:\data\temporary", r"C:\other\temporary").unwrap());
        assert!(!same_source(r"C:\data\temporary", r"C:\data\other").unwrap());
        assert!(file_path(&format!(r"C:\{}\file", "a\\".repeat(16384))).is_err());
    }

    #[test]
    fn buffer_sizes_are_utf16_bytes_and_checked() {
        assert_eq!(buffer_length(24, 13).unwrap(), (26, 50));
        assert_eq!(buffer_length(24, 255).unwrap(), (510, 534));
        for (header, units) in [(24, 0), (24, 256), (usize::MAX, 1), (u32::MAX as usize, 1)] {
            assert!(buffer_length(header, units).is_err());
        }
    }

    #[test]
    fn maps_nt_errors_and_never_treats_pending_as_completed() {
        assert!(rename_result(0, |_| panic!("success must not map an error")).is_ok());
        let status = 0xc000_0043u32 as i32;
        let error = rename_result(status, |actual| {
            assert_eq!(actual, status);
            32
        })
        .unwrap_err();
        assert_eq!(error.raw_os_error(), Some(32));
        assert!(rename_result(0x103, |_| panic!("pending is not an NT error")).is_err());
    }
}
