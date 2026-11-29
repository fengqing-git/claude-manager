//! Sizes written by people, such as `4G` or `4096M`.

/// Parses a size into mebibytes. A plain number means gibibytes.
pub(crate) fn parse_mebibytes(text: &str) -> Option<u32> {
    let text = text.trim();
    let split = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let number: u64 = number.parse().ok()?;
    let factor: u64 = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "g" | "gb" | "gib" => 1024,
        "m" | "mb" | "mib" => 1,
        "t" | "tb" | "tib" => 1024 * 1024,
        _ => return None,
    };
    u32::try_from(number.checked_mul(factor)?).ok()
}

/// Parses a size into whole gibibytes.
pub(crate) fn parse_gibibytes(text: &str) -> Option<u32> {
    let mebibytes = parse_mebibytes(text)?;
    mebibytes.is_multiple_of(1024).then_some(mebibytes / 1024)
}

/// `4096` MiB as `4 GB`, or `1536 MB` when not whole.
pub(crate) fn format_mebibytes(mebibytes: u32) -> String {
    if mebibytes.is_multiple_of(1024) {
        format!("{} GB", mebibytes / 1024)
    } else {
        format!("{mebibytes} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_spellings() {
        assert_eq!(parse_mebibytes("4G"), Some(4096));
        assert_eq!(parse_mebibytes("4gb"), Some(4096));
        assert_eq!(parse_mebibytes("2048M"), Some(2048));
        assert_eq!(parse_mebibytes("8"), Some(8192));
        assert_eq!(parse_mebibytes("1T"), Some(1024 * 1024));
        assert_eq!(parse_mebibytes("x"), None);
        assert_eq!(parse_mebibytes("4X"), None);
        assert_eq!(parse_gibibytes("64G"), Some(64));
        assert_eq!(parse_gibibytes("1536M"), None);
        assert_eq!(format_mebibytes(4096), "4 GB");
        assert_eq!(format_mebibytes(1536), "1536 MB");
    }
}
