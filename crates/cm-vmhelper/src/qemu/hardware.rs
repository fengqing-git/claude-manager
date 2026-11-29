//! Validation at the QEMU process boundary.

pub(super) fn valid_disk_serial(serial: &str) -> bool {
    (1..=20).contains(&serial.len())
        && serial
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b' '))
}

pub(super) fn valid_smbios(values: &[String]) -> bool {
    if values.len() > 8 {
        return false;
    }
    let mut kinds = Vec::with_capacity(values.len());
    for value in values {
        if value.len() > 512
            || !value.is_ascii()
            || value.bytes().any(|byte| byte.is_ascii_control())
        {
            return false;
        }
        let fields = fields(value);
        let Some(("type", kind)) = fields.first().and_then(|field| field.split_once('=')) else {
            return false;
        };
        let allowed: &[&str] = match kind {
            "0" => &["vendor", "version", "date", "release", "uefi", "vm"],
            "1" => &[
                "manufacturer",
                "product",
                "version",
                "serial",
                "uuid",
                "sku",
                "family",
            ],
            "2" => &[
                "manufacturer",
                "product",
                "version",
                "serial",
                "asset",
                "location",
            ],
            "3" => &["manufacturer", "version", "serial", "asset", "sku"],
            "4" => &[
                "sock_pfx",
                "manufacturer",
                "version",
                "part",
                "processor-family",
            ],
            "17" => &["loc_pfx", "bank", "manufacturer", "serial", "part", "speed"],
            "41" => &["designation", "kind", "instance", "pcidev"],
            _ => return false,
        };
        if kinds.contains(&kind) {
            return false;
        }
        let mut keys = Vec::with_capacity(fields.len());
        for field in fields.iter().skip(1) {
            let Some((key, _)) = field.split_once('=') else {
                return false;
            };
            if !allowed.contains(&key) || keys.contains(&key) {
                return false;
            }
            keys.push(key);
        }
        if kind == "41"
            && value
                != "type=41,designation=Onboard LAN,kind=ethernet,instance=1,pcidev=managed-net"
        {
            return false;
        }
        kinds.push(kind);
    }
    true
}

/// A doubled comma belongs to a value, not to QEMU's option list.
fn fields(value: &str) -> Vec<&str> {
    let bytes = value.as_bytes();
    let mut result = Vec::new();
    let mut start = 0;
    let mut index = 0;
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
mod tests {
    use super::*;

    #[test]
    fn accepts_escaped_manufacturers_and_the_managed_nic_reference() {
        assert!(valid_smbios(&[
            "type=2,manufacturer=Micro-Star International Co.,, Ltd.,serial=ABC".into(),
            "type=41,designation=Onboard LAN,kind=ethernet,instance=1,pcidev=managed-net".into(),
        ]));
    }

    #[test]
    fn refuses_file_inputs_unknown_fields_repeated_keys_and_unmanaged_devices() {
        for value in [
            "type=1,file=/private/secret",
            "type=11,path=/private/secret",
            "type=1,manufacturer=ok,type=2",
            "type=1,serial=one,serial=two",
            "type=1,serial=one,",
            "type=41,designation=Onboard LAN,kind=ethernet,instance=1,pcidev=other",
            "type=1,serial=one\n",
        ] {
            assert!(!valid_smbios(&[value.into()]), "{value:?}");
        }
        assert!(!valid_smbios(&["type=1".into(), "type=1".into()]));
    }

    #[test]
    fn disk_serials_cannot_add_qemu_options() {
        assert!(valid_disk_serial("SSD-1234_56.A"));
        for value in [
            "",
            "012345678901234567890",
            "serial,bootindex=1",
            "serial\n",
        ] {
            assert!(!valid_disk_serial(value));
        }
    }
}
