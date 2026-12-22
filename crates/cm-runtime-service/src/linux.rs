use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub(crate) mod devices;
mod hardware;
use hardware::{valid_disk_serial, valid_smbios};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linux {
    pub account: Uuid,
    pub release_id: String,
    pub cpus: u16,
    pub memory_mib: u64,
    pub mac: String,
    pub ethernet_port: u16,
    pub management_port: u16,
    /// `-smbios` values for the machine the account presents. The daemon is not trusted with
    /// QEMU's command line, so each value is checked again here.
    #[serde(default)]
    pub smbios: Vec<String>,
    /// The root disk's virtio serial number, as the account's profile gives it.
    #[serde(default)]
    pub disk_serial: Option<String>,
    #[serde(default)]
    pub presentation: Option<cm_model::HardwarePresentation>,
    #[serde(default)]
    pub disk_identity: Option<cm_model::DiskIdentity>,
    #[serde(default)]
    pub cpu_brand: Option<String>,
    /// The folder outside the data folder that holds the account's files, in a folder named after
    /// the account. Left out for the data folder, whose request stays as it always was. The
    /// daemon is not trusted with paths either: `linux_location_policy` judges it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage: Option<String>,
}
impl Linux {
    pub(crate) fn chassis_table(&self) -> std::io::Result<Option<Vec<u8>>> {
        self.presentation
            .as_ref()
            .map(|presentation| presentation.chassis_table(&self.smbios))
            .transpose()
            .map(Option::flatten)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))
    }

    pub fn validate(&self) -> std::io::Result<()> {
        let mac = self
            .mac
            .split(':')
            .map(|byte| u8::from_str_radix(byte, 16))
            .collect::<Result<Vec<_>, _>>();
        if self.account.is_nil()
            || self.release_id.is_empty()
            || self.release_id.len() > 80
            || self.release_id.chars().any(char::is_control)
            || !(1..=64).contains(&self.cpus)
            || !(256..=1_048_576).contains(&self.memory_mib)
            || self.ethernet_port == self.management_port
            || [self.ethernet_port, self.management_port]
                .iter()
                .any(|p| *p < 1024 || *p == 5037 || (5554..=5585).contains(p))
            || self.mac.len() != 17
            || !mac
                .as_ref()
                .is_ok_and(|bytes| bytes.len() == 6 && bytes[0] & 1 == 0)
            || !valid_smbios(&self.smbios)
            || self.storage.as_deref().is_some_and(|folder| {
                folder.is_empty() || folder.len() > 1024 || folder.chars().any(char::is_control)
            })
            || self
                .disk_serial
                .as_deref()
                .is_some_and(|serial| !valid_disk_serial(serial))
            || !devices::valid(
                self.presentation.as_ref(),
                self.disk_identity.as_ref(),
                self.disk_serial.as_deref(),
                cm_model::HardwareArch::X86_64,
            )
            || match (&self.presentation, &self.cpu_brand) {
                (Some(_), Some(brand)) => {
                    brand.is_empty()
                        || brand.len() > 48
                        || brand.contains(',')
                        || !brand.bytes().all(|byte| (0x20..=0x7e).contains(&byte))
                }
                (None, None) => false,
                _ => true,
            }
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid Linux guest configuration",
            ));
        }
        self.chassis_table()?;
        Ok(())
    }
}
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QmpCommand {
    Capabilities,
    QueryStatus,
    Continue,
    PowerDown,
    Quit,
    ReadUartConsole,
    ReadVirtioConsole,
    /// Read-only: the disks' I/O counters, for the account's usage meters.
    QueryBlockstats,
}
impl QmpCommand {
    pub fn execute(self) -> &'static str {
        match self {
            Self::Capabilities => "qmp_capabilities",
            Self::QueryStatus => "query-status",
            Self::Continue => "cont",
            Self::PowerDown => "system_powerdown",
            Self::Quit => "quit",
            Self::QueryBlockstats => "query-blockstats",
            Self::ReadUartConsole | Self::ReadVirtioConsole => "ringbuf-read",
        }
    }

    pub fn message(self, id: u64) -> serde_json::Value {
        let mut message = serde_json::json!({"execute": self.execute(), "id": id});
        let device = match self {
            Self::ReadUartConsole => Some("cm-uart-log"),
            Self::ReadVirtioConsole => Some("cm-hvc-log"),
            _ => None,
        };
        if let Some(device) = device {
            message["arguments"] = serde_json::json!({
                "device": device,
                "size": 16384,
                "format": "base64",
            });
        }
        message
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn existing_qmp_commands_keep_their_original_message_shape() {
        for (command, execute) in [
            (QmpCommand::Capabilities, "qmp_capabilities"),
            (QmpCommand::QueryStatus, "query-status"),
            (QmpCommand::Continue, "cont"),
            (QmpCommand::PowerDown, "system_powerdown"),
            (QmpCommand::Quit, "quit"),
        ] {
            assert_eq!(
                command.message(17),
                serde_json::json!({"execute": execute, "id": 17})
            );
        }
    }

    #[test]
    fn disk_counters_are_a_plain_query_without_arguments() {
        let command = QmpCommand::QueryBlockstats;
        assert_eq!(
            command.message(31),
            serde_json::json!({"execute": "query-blockstats", "id": 31})
        );
        assert_eq!(serde_json::to_value(command).unwrap(), "query_blockstats");
        assert!(matches!(
            serde_json::from_value(serde_json::json!("query_blockstats")),
            Ok(QmpCommand::QueryBlockstats)
        ));
        assert!(
            serde_json::from_value::<QmpCommand>(serde_json::json!({
                "query_blockstats": {"device": "caller-controlled"}
            }))
            .is_err()
        );
    }

    #[test]
    fn console_reads_have_fixed_devices_sizes_and_encoding() {
        for (command, device, serialized) in [
            (
                QmpCommand::ReadUartConsole,
                "cm-uart-log",
                "read_uart_console",
            ),
            (
                QmpCommand::ReadVirtioConsole,
                "cm-hvc-log",
                "read_virtio_console",
            ),
        ] {
            assert_eq!(
                command.message(23),
                serde_json::json!({
                    "execute": "ringbuf-read", "id": 23,
                    "arguments": {"device": device, "size": 16384, "format": "base64"},
                })
            );
            assert_eq!(serde_json::to_value(command).unwrap(), serialized);
            assert!(
                serde_json::from_value::<QmpCommand>(serde_json::json!({
                    (serialized): {"device": "caller-controlled", "size": 65536}
                }))
                .is_err()
            );
        }
    }

    #[test]
    fn excludes_unbounded_or_multicast_requests() {
        let mut request = Linux {
            account: Uuid::from_u128(1),
            release_id: "test".into(),
            cpus: 4,
            memory_mib: 4096,
            mac: "02:01:02:03:04:05".into(),
            ethernet_port: 40001,
            management_port: 40002,
            smbios: Vec::new(),
            disk_serial: None,
            presentation: None,
            disk_identity: None,
            cpu_brand: None,
            storage: None,
        };
        assert!(request.validate().is_ok());
        request.mac = "ff:ff:ff:ff:ff:ff".into();
        assert!(request.validate().is_err());
        request.mac = "02:01:02:03:04:05".into();
        request.management_port = request.ethernet_port;
        assert!(request.validate().is_err());
    }
}
