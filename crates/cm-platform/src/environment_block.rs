//! Environment blocks as Windows hands them out: `NAME=value` texts in UTF-16, a zero after
//! each, and an empty one last. Plain units, so that it is tested on every platform.

/// The names and values in `block`. Names that begin with `=` are left out: Windows keeps the
/// current folder of each drive under them, which is each program's own.
pub(crate) fn entries(block: &[u16]) -> impl Iterator<Item = (&[u16], &[u16])> {
    const EQUALS: u16 = b'=' as u16;
    block
        .split(|unit| *unit == 0)
        .take_while(|entry| !entry.is_empty())
        .filter_map(|entry| {
            let at = entry.iter().position(|unit| *unit == EQUALS)?;
            (at > 0).then(|| (&entry[..at], &entry[at + 1..]))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(block: &str) -> Vec<(String, String)> {
        let units: Vec<u16> = block.encode_utf16().collect();
        entries(&units)
            .map(|(name, value)| {
                (
                    String::from_utf16(name).unwrap(),
                    String::from_utf16(value).unwrap(),
                )
            })
            .collect()
    }

    #[test]
    fn reads_names_and_values_up_to_the_empty_text() {
        let block = "Path=C:\\bin;D:\\x=y\0USERNAME=小陳\0EMPTY=\0\0LATER=1\0";
        assert_eq!(
            read(block),
            [
                ("Path".to_owned(), "C:\\bin;D:\\x=y".to_owned()),
                ("USERNAME".to_owned(), "小陳".to_owned()),
                ("EMPTY".to_owned(), String::new()),
            ]
        );
        assert!(read("\0\0").is_empty());
        assert!(read("").is_empty());
    }

    #[test]
    fn leaves_out_the_current_folders_of_drives_and_texts_without_a_value() {
        assert_eq!(
            read("=C:=C:\\Windows\0=ExitCode=0\0broken\0A=1\0\0"),
            [("A".to_owned(), "1".to_owned())]
        );
    }
}
