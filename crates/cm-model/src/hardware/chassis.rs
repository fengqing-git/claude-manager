use super::profile::{HardwareError, field};

const TYPE3_LENGTH: usize = 22;
const MAX_FIELDS_LENGTH: usize = 512;

pub(super) fn table(values: &[String], kind: u8) -> Result<Vec<u8>, HardwareError> {
    if !(1..=36).contains(&kind) || values.len() > 8 {
        return Err(invalid());
    }
    let mut selected = values
        .iter()
        .filter(|value| value.split(',').next() == Some("type=3"));
    let value = selected.next().ok_or_else(invalid)?;
    if selected.next().is_some()
        || value.len() > MAX_FIELDS_LENGTH
        || !value.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
    {
        return Err(invalid());
    }
    let mut strings: [Option<String>; 5] = Default::default();
    for entry in fields(value).into_iter().skip(1) {
        let (key, value) = entry.split_once('=').ok_or_else(invalid)?;
        let (index, limit) = match key {
            "manufacturer" => (0, 64),
            "version" => (1, 48),
            "serial" => (2, 48),
            "asset" => (3, 48),
            "sku" => (4, 48),
            _ => return Err(invalid()),
        };
        let decoded = value.replace(",,", ",");
        if strings[index].is_some() || decoded.is_empty() || decoded.len() > limit {
            return Err(invalid());
        }
        strings[index] = Some(decoded);
    }
    if strings[..4].iter().any(Option::is_none) {
        return Err(invalid());
    }
    let mut result = vec![0u8; TYPE3_LENGTH];
    result[0] = 3;
    result[1] = TYPE3_LENGTH as u8;
    result[2..4].copy_from_slice(&0x0300u16.to_le_bytes());
    result[4] = 1;
    result[5] = kind;
    result[6..9].copy_from_slice(&[2, 3, 4]);
    result[9..13].copy_from_slice(&[3, 3, 3, 2]);
    result[21] = if strings[4].is_some() { 5 } else { 0 };
    for string in strings.into_iter().flatten() {
        result.extend_from_slice(string.as_bytes());
        result.push(0);
    }
    result.push(0);
    Ok(result)
}

fn invalid() -> HardwareError {
    field(
        "presentation.chassisType",
        "has invalid SMBIOS chassis fields",
    )
}

fn fields(value: &str) -> Vec<&str> {
    let bytes = value.as_bytes();
    let mut result = Vec::new();
    let (mut start, mut index) = (0, 0);
    while index < bytes.len() {
        if bytes[index] == b',' {
            if bytes.get(index + 1) == Some(&b',') {
                index += 2;
                continue;
            }
            result.push(&value[start..index]);
            start = index + 1;
        }
        index += 1;
    }
    result.push(&value[start..]);
    result
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const VALID: &str = "type=3,manufacturer=Apple Inc.,version=MacBook Pro,serial=ABCD,asset=EFGH";

    #[test]
    fn encodes_only_the_chassis_table_with_the_standard_handle_and_string_terminator() {
        let bytes = table(&[VALID.into()], 10).unwrap();
        assert_eq!(&bytes[..13], &[3, 22, 0, 3, 1, 10, 2, 3, 4, 3, 3, 3, 2]);
        assert_eq!(&bytes[13..22], &[0; 9]);
        assert_eq!(&bytes[22..], b"Apple Inc.\0MacBook Pro\0ABCD\0EFGH\0\0");
    }

    #[test]
    fn escaped_commas_and_optional_sku_remain_data_in_the_binary_table() {
        let input = VALID.replace("Apple Inc.", "Vendor,, Inc.") + ",sku=Notebook";
        let bytes = table(&[input], 10).unwrap();
        assert_eq!(bytes[21], 5);
        assert_eq!(
            &bytes[22..],
            b"Vendor, Inc.\0MacBook Pro\0ABCD\0EFGH\0Notebook\0\0"
        );
    }

    #[test]
    fn rejects_missing_duplicate_or_unknown_fields_and_other_table_types() {
        for input in [
            "type=3",
            "type=30,manufacturer=Apple Inc.,version=MacBook Pro,serial=ABCD,asset=EFGH",
            "type=3,file=/private/secret",
            "type=3,manufacturer=Apple Inc.,version=MacBook Pro,serial=ABCD,asset=EFGH,serial=IJKL",
            "type=3,manufacturer=Apple Inc.,version=MacBook Pro,serial=,asset=EFGH",
            "type=3,manufacturer=Apple Inc.,version=MacBook Pro,serial=ABCD,asset=EFGH\0",
        ] {
            assert!(table(&[input.into()], 10).is_err(), "{input:?}");
        }
        assert!(table(&[VALID.into(), VALID.into()], 10).is_err());
        for kind in [0, 37, 128, 255] {
            assert!(table(&[VALID.into()], kind).is_err());
        }
        assert!(table(&[VALID.replace("ABCD", &"A".repeat(49))], 10).is_err());
    }
}
