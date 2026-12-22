use std::io;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use uuid::Uuid;

pub const VERSION: u32 = 1;
pub const PIPE: &str = r"\\.\pipe\claude-manager-runtime-v1";
pub const SERVICE: &str = "ClaudeManagerRuntime";
pub const MAX_FRAME: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Envelope {
    pub version: u32,
    pub request: Request,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "action",
    content = "parameters",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Request {
    StartLinux(Box<crate::linux::Linux>),
    Qmp {
        lease: Uuid,
        command: crate::linux::QmpCommand,
        id: u64,
    },
    Stop {
        lease: Uuid,
    },
    Inspect {
        lease: Uuid,
    },
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "event",
    content = "parameters",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Event {
    Started { lease: Uuid, pid: u32 },
    Output { stderr: bool, base64: String },
    Exited { code: u32 },
    Rejected { code: String },
    Running { pid: u32 },
}

pub async fn read<T: serde::de::DeserializeOwned>(
    stream: &mut (impl AsyncRead + Unpin),
) -> io::Result<T> {
    let length = stream.read_u32_le().await? as usize;
    if length == 0 || length > MAX_FRAME {
        return Err(invalid("invalid broker frame length"));
    }
    let mut bytes = vec![0u8; length];
    stream.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).map_err(|_| invalid("invalid broker message"))
}

pub async fn write<T: Serialize>(
    stream: &mut (impl AsyncWrite + Unpin),
    value: &T,
) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    if bytes.is_empty() || bytes.len() > MAX_FRAME {
        return Err(invalid("broker message exceeds limit"));
    }
    stream.write_u32_le(bytes.len() as u32).await?;
    stream.write_all(&bytes).await?;
    stream.flush().await
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_oversized_frames_before_allocating_the_body() {
        let bytes = (MAX_FRAME as u32 + 1).to_le_bytes();
        assert!(read::<Envelope>(&mut &bytes[..]).await.is_err());
    }

    #[tokio::test]
    async fn rejects_unknown_launch_fields_and_versions_are_explicit() {
        let value = br#"{"version":1,"request":{"action":"stop","parameters":{"lease":"00000000-0000-0000-0000-000000000001"}},"exe":"cmd.exe"}"#;
        let mut frame = Vec::from((value.len() as u32).to_le_bytes());
        frame.extend(value);
        assert!(read::<Envelope>(&mut &frame[..]).await.is_err());
    }
}

#[cfg(test)]
mod validation_tests {
    use super::*;

    fn request() -> crate::linux::Linux {
        crate::linux::Linux {
            account: Uuid::from_u128(1),
            release_id: "windows-test-1".into(),
            cpus: 4,
            memory_mib: 4096,
            mac: "02:00:00:00:00:01".into(),
            ethernet_port: 40001,
            management_port: 40002,
            smbios: Vec::new(),
            disk_serial: None,
            presentation: None,
            disk_identity: None,
            cpu_brand: None,
            storage: None,
        }
    }

    #[test]
    fn a_new_guest_requires_a_bounded_cpu_brand_and_complete_disk_identity() {
        let mut request = request();
        let profile = cm_model::HardwareProfile::generate_new(
            cm_model::HardwareArch::X86_64,
            [0x51; 32],
            &[],
            4096,
        )
        .unwrap();
        let mut disk = profile.disks[0].clone();
        disk.serial.truncate(20);
        request.disk_serial = Some(disk.serial.clone());
        request.disk_identity = Some(disk);
        request.smbios = vec![format!(
            "type=3,manufacturer={},version={},serial={},asset={}",
            profile.chassis.manufacturer,
            profile.chassis.version,
            profile.chassis.serial,
            profile.chassis.asset_tag,
        )];
        request.presentation = profile.presentation;
        request.cpu_brand = Some(profile.cpu.brand.chars().take(48).collect());
        request.validate().unwrap();
        for brand in [
            None,
            Some("".into()),
            Some("B".repeat(49)),
            Some("brand\n".into()),
            Some("非 ASCII".into()),
            Some("Example,-sse4.2".into()),
        ] {
            request.cpu_brand = brand;
            assert!(request.validate().is_err());
        }
        let mut legacy = self::request();
        legacy.cpu_brand = Some("New brand".into());
        assert!(legacy.validate().is_err());
    }

    #[tokio::test]
    async fn framed_roundtrip_and_truncation_are_checked() {
        let value = Envelope {
            version: VERSION,
            request: Request::StartLinux(Box::new(request())),
        };
        let mut encoded = Vec::new();
        write(&mut encoded, &value).await.expect("encode");
        let decoded: Envelope = read(&mut encoded.as_slice()).await.expect("decode");
        assert_eq!(decoded.version, VERSION);
        assert!(
            read::<Envelope>(&mut &encoded[..encoded.len() - 1])
                .await
                .is_err()
        );
        assert!(read::<Envelope>(&mut &[0, 0, 0, 0][..]).await.is_err());
    }

    #[tokio::test]
    async fn a_start_in_the_data_folder_is_what_services_always_got() {
        let value = Envelope {
            version: VERSION,
            request: Request::StartLinux(Box::new(request())),
        };
        let mut encoded = Vec::new();
        write(&mut encoded, &value).await.unwrap();
        assert_eq!(
            std::str::from_utf8(&encoded[4..]).unwrap(),
            r#"{"version":1,"request":{"action":"start_linux","parameters":{"account":"00000000-0000-0000-0000-000000000001","release_id":"windows-test-1","cpus":4,"memory_mib":4096,"mac":"02:00:00:00:00:01","ethernet_port":40001,"management_port":40002,"smbios":[],"disk_serial":null,"presentation":null,"disk_identity":null,"cpu_brand":null}}}"#
        );
    }

    #[tokio::test]
    async fn a_disk_location_travels_as_named_and_is_bounded() {
        let mut request = request();
        request.storage = Some(r"D:\資料\Claude Manager Linux".into());
        request.validate().unwrap();
        let mut encoded = Vec::new();
        write(&mut encoded, &request).await.unwrap();
        let decoded: crate::linux::Linux = read(&mut encoded.as_slice()).await.unwrap();
        assert_eq!(decoded.storage, request.storage);
        for storage in ["", "D:\\Data\nfolder", "D:\\Data\0", &"a".repeat(1025)] {
            request.storage = Some(storage.into());
            assert!(request.validate().is_err(), "{storage:?}");
        }
    }

    #[tokio::test]
    async fn rejects_unknown_actions() {
        let value = br#"{"version":1,"request":{"action":"start_unknown","parameters":{}}}"#;
        let mut frame = Vec::from((value.len() as u32).to_le_bytes());
        frame.extend(value);
        assert!(read::<Envelope>(&mut &frame[..]).await.is_err());
    }
}
