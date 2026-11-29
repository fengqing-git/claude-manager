pub(super) fn allowed(variant: &str, role: &str, sandbox: Option<&str>) -> bool {
    match (variant, role, sandbox) {
        ("utility", "utility", Some("service_with_jit")) => false,
        ("utility", "utility" | "gpu-process", _) => true,
        ("renderer", "renderer", _) => true,
        ("renderer", "utility", Some("service_with_jit")) => true,
        ("gpu-process", "gpu-process", _) => true,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_chromiums_native_helper_variants() {
        for (variant, role, sandbox) in [
            ("utility", "utility", Some("network")),
            ("utility", "utility", Some("none")),
            ("utility", "gpu-process", None),
            ("gpu-process", "gpu-process", None),
            ("renderer", "renderer", None),
            ("renderer", "utility", Some("service_with_jit")),
        ] {
            assert!(allowed(variant, role, sandbox));
        }
    }

    #[test]
    fn rejects_entitlement_and_role_mismatches() {
        for (variant, role, sandbox) in [
            ("utility", "renderer", None),
            ("utility", "utility", Some("service_with_jit")),
            ("renderer", "utility", Some("network")),
            ("renderer", "utility", Some("none")),
            ("renderer", "gpu-process", None),
            ("gpu-process", "utility", Some("network")),
            ("gpu-process", "renderer", None),
            ("utility", "unknown", None),
        ] {
            assert!(!allowed(variant, role, sandbox));
        }
    }
}
