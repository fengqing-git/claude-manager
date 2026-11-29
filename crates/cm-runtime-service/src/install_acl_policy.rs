pub(crate) const INSTALLED_OBJECT_WRITE_MASK: u32 = 0x500d_0156;
pub(crate) const VOLUME_ROOT_WRITE_MASK: u32 = 0x500c_0040;

pub(crate) fn writes_installed_object(mask: u32, verified_volume_root: bool) -> bool {
    let forbidden = if verified_volume_root {
        VOLUME_ROOT_WRITE_MASK
    } else {
        INSTALLED_OBJECT_WRITE_MASK
    };
    mask & forbidden != 0
}

pub(crate) fn is_volume_guid_root(path: &str) -> bool {
    let Some(guid) = path
        .strip_prefix(r"\\?\Volume{")
        .and_then(|value| value.strip_suffix("}\\"))
    else {
        return false;
    };
    guid.len() == 36
        && guid.bytes().enumerate().all(|(index, byte)| {
            if matches!(index, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_root_modify_permission_does_not_allow_replacing_installed_files() {
        let authenticated_users_modify = 0x0013_01bf;
        assert!(!writes_installed_object(authenticated_users_modify, true));
        assert!(writes_installed_object(authenticated_users_modify, false));
        for harmless_on_root in [0x0001_0000, 0x10, 0x100, 0x2, 0x4] {
            assert!(!writes_installed_object(harmless_on_root, true));
            assert!(writes_installed_object(harmless_on_root, false));
        }
        assert!(!writes_installed_object(0x0012_00a9, false));
    }

    #[test]
    fn root_and_normal_directories_reject_every_dangerous_permission() {
        for dangerous in [0x40, 0x0004_0000, 0x0008_0000, 0x4000_0000, 0x1000_0000] {
            assert!(writes_installed_object(dangerous, true));
            assert!(writes_installed_object(dangerous, false));
            assert!(writes_installed_object(0x0013_01bf | dangerous, true));
        }
        assert_eq!(INSTALLED_OBJECT_WRITE_MASK, 0x500d_0156);
        assert_eq!(VOLUME_ROOT_WRITE_MASK, 0x500c_0040);
    }

    #[test]
    fn only_a_complete_volume_guid_root_is_accepted() {
        assert!(is_volume_guid_root(
            r"\\?\Volume{01234567-89ab-cdef-0123-456789ABCDEF}\"
        ));
        for path in [
            r"D:\",
            r"\\?\D:\",
            r"\Device\HarddiskVolume5\",
            r"\\server\share\",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\folder",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\\",
            r"\\?\Volume{0123456789ab-cdef-0123-456789abcdef}\",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdeg}\",
            r"\\?\Volume{}\",
        ] {
            assert!(!is_volume_guid_root(path), "accepted {path:?}");
        }
    }
}
