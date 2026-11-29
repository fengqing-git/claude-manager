pub(crate) fn removes_legacy_allow(kind: u8, sid: &str, legacy: &str) -> bool {
    kind == 0 && sid == legacy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migration_removes_only_this_accounts_legacy_allow_ace() {
        let legacy = "S-1-15-2-1-2-3-4-5-6-7";
        assert!(removes_legacy_allow(0, legacy, legacy));
        for (kind, sid) in [
            (1, legacy),
            (5, legacy),
            (0, "S-1-15-2-8-2-3-4-5-6-7"),
            (0, "S-1-15-3-1024-1-2-3-4-5-6-7-8"),
            (0, "S-1-15-2-1"),
            (0, "S-1-5-18"),
            (0, "S-1-5-21-1-2-3-1001"),
        ] {
            assert!(!removes_legacy_allow(kind, sid, legacy));
        }
    }
}
