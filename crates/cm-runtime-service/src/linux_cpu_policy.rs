//! Windows Linux guest CPU arguments shared by the broker and client.

pub const ARGUMENTS: [&str; 4] = [
    "-accel",
    "whpx",
    "-cpu",
    "qemu64,+ssse3,+sse4.1,+sse4.2,+popcnt",
];

/// QEMU splits x86 `-cpu` options on every comma and has no escape for them, so commas
/// are dropped rather than doubled.
pub fn model(brand: Option<&str>) -> String {
    match brand {
        Some(brand) => format!("{},model-id={}", ARGUMENTS[3], brand.replace(',', "")),
        None => ARGUMENTS[3].to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brand_changes_only_the_cpuid_text_and_cannot_append_features() {
        assert_eq!(model(None), ARGUMENTS[3]);
        assert_eq!(
            model(Some("Example,-sse4.2,vendor=AuthenticAMD")),
            format!(
                "{},model-id=Example-sse4.2vendor=AuthenticAMD",
                ARGUMENTS[3]
            )
        );
    }
}
