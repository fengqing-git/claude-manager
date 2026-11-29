use std::io;

const MAX_ENVIRONMENT_UNITS: usize = 32767;

pub(crate) fn encode(private_directory: &str, system_root: &str) -> io::Result<Vec<u16>> {
    if [private_directory, system_root]
        .iter()
        .any(|value| value.is_empty() || value.contains('\0'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid Linux environment path",
        ));
    }
    let path = format!("{system_root}\\System32");
    let mut environment = Vec::new();
    for (name, value) in [
        ("LOCALAPPDATA", private_directory),
        ("PATH", path.as_str()),
        ("SystemRoot", system_root),
    ] {
        environment.extend(name.encode_utf16());
        environment.push(u16::from(b'='));
        environment.extend(value.encode_utf16());
        environment.push(0);
    }
    environment.push(0);
    if environment.len() > MAX_ENVIRONMENT_UNITS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "environment exceeds limit",
        ));
    }
    Ok(environment)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SYSTEM: &str = r"C:\Windows";

    #[test]
    fn only_the_three_required_variables_are_sorted_and_double_terminated() {
        let private = r"C:\Users\test\private-account\vm";
        let environment = encode(private, SYSTEM).unwrap();
        assert_eq!(
            String::from_utf16(&environment).unwrap(),
            format!(
                "LOCALAPPDATA={private}\0PATH=C:\\Windows\\System32\0SystemRoot=C:\\Windows\0\0"
            )
        );
        assert_eq!(environment.iter().filter(|&&unit| unit == 0).count(), 4);
    }

    #[test]
    fn empty_paths_and_embedded_nuls_are_rejected() {
        for (private, system) in [
            ("", SYSTEM),
            ("private", ""),
            ("private\0other", SYSTEM),
            ("private", "C:\\Windows\0other"),
        ] {
            assert_eq!(
                encode(private, system).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn the_limit_counts_utf16_units_including_the_final_nuls() {
        let overhead = encode("x", SYSTEM).unwrap().len() - 1;
        let private = "x".repeat(MAX_ENVIRONMENT_UNITS - overhead);
        assert_eq!(
            encode(&private, SYSTEM).unwrap().len(),
            MAX_ENVIRONMENT_UNITS
        );
        assert!(encode(&(private + "x"), SYSTEM).is_err());
        let non_bmp = "😀".repeat((MAX_ENVIRONMENT_UNITS - overhead) / 2 + 1);
        assert!(encode(&non_bmp, SYSTEM).is_err());
    }
}
