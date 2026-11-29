use std::io::Read;
use std::path::Path;

use cm_model::InstanceId;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::super::{Result, failed};
use super::config::{ensure, owned_file};
use super::daemon::Running;

const PROBE: &str = r#"
import fcntl,json,pathlib,socket,struct,sys
def read(path,limit):
 with open(path,encoding='ascii') as source:value=source.read(limit+1).strip()
 if not value or len(value)>limit:raise ValueError('invalid metadata')
 return value
root=pathlib.Path('/sys/class/net');names=sorted(root.iterdir())
if len(names)>16:raise ValueError('too many interfaces')
interfaces=[path for path in names if read(path/'type',8)=='1']
if len(interfaces)!=1:raise ValueError('unexpected interfaces')
interface=interfaces[0]
if len(interface.name.encode('ascii'))>15:raise ValueError('invalid interface')
with socket.socket(socket.AF_INET,socket.SOCK_DGRAM) as channel:
 address=socket.inet_ntoa(fcntl.ioctl(channel.fileno(),0x8915,struct.pack('256s',interface.name.encode('ascii')))[20:24])
print(json.dumps({'nonce':sys.argv[1],'bootId':read('/proc/sys/kernel/random/boot_id',36),'interface':interface.name,'mac':read(interface/'address',17),'address':address}))
"#;

pub(super) async fn probe(
    running: &Running,
    id: InstanceId,
    project: &Path,
    nonce: &str,
    source: InstanceId,
) -> Result<Value> {
    let value = super::checks::shell_json(running, id, project, PROBE, &[nonce.to_owned()]).await?;
    validate(&value, nonce, source)?;
    Ok(value)
}

fn validate(value: &Value, nonce: &str, source: InstanceId) -> Result<()> {
    let boot = value["bootId"]
        .as_str()
        .and_then(|value| uuid::Uuid::parse_str(value).ok())
        .filter(|value| !value.is_nil());
    let interface = value["interface"].as_str().unwrap_or_default();
    ensure(
        value["nonce"] == nonce
            && boot.is_some()
            && !interface.is_empty()
            && interface.len() <= 15
            && interface
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
            && value["address"] == "10.98.0.2"
            && value["mac"] == cm_vm::MacAddress::for_instance(&source.to_string()).to_string(),
        "linux_network_identity_mismatch",
    )
}

/// The only per-machine state QEMU keeps outside the disks.
pub(super) fn machine_state(instance: &Path) -> Result<Value> {
    const LIMIT: u64 = 256 << 20;
    let mut file = owned_file(&instance.join("vm/uefi-vars.fd"))?;
    let size = file
        .metadata()
        .map_err(|_| failed("machine_identity_metadata"))?
        .len();
    ensure((1..=LIMIT).contains(&size), "machine_identity_size")?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("machine_identity_read"))?;
    ensure(bytes.len() as u64 == size, "machine_identity_changed")?;
    let hash: String = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok(json!({"bytes":size,"sha256":hash}))
}

pub(super) fn simultaneous(source: &Value, target: &Value) -> Result<()> {
    ensure(
        source["mac"].is_string()
            && source["mac"] == target["mac"]
            && source["address"] == target["address"]
            && source["bootId"].is_string()
            && target["bootId"].is_string()
            && source["bootId"] != target["bootId"],
        "simultaneous_linux_identity_mismatch",
    )
}

#[test]
fn copied_linux_requires_original_mac_and_real_guest_address() {
    let source = InstanceId::generate();
    let target = InstanceId::generate();
    let valid = json!({"nonce":"owned","bootId":uuid::Uuid::new_v4(),"interface":"enp0s1","mac":cm_vm::MacAddress::for_instance(&source.to_string()).to_string(),"address":"10.98.0.2"});
    assert!(validate(&valid, "owned", source).is_ok());
    assert!(validate(&valid, "owned", target).is_err());
    for (field, invalid) in [
        ("nonce", json!("other")),
        ("bootId", json!(uuid::Uuid::nil())),
        ("interface", json!("bad/interface")),
        ("address", json!("127.0.0.1")),
    ] {
        let mut wrong = valid.clone();
        wrong[field] = invalid;
        assert!(validate(&wrong, "owned", source).is_err());
    }
}

#[test]
fn simultaneous_linux_requires_distinct_boots_and_matching_nics() {
    let first =
        json!({"bootId":uuid::Uuid::new_v4(),"mac":"02:00:00:00:00:01","address":"10.98.0.2"});
    let mut second = first.clone();
    assert!(simultaneous(&first, &second).is_err());
    second["bootId"] = json!(uuid::Uuid::new_v4());
    assert!(simultaneous(&first, &second).is_ok());
    second["mac"] = "02:00:00:00:00:02".into();
    assert!(simultaneous(&first, &second).is_err());
    assert!(simultaneous(&Value::Null, &Value::Null).is_err());
}

#[test]
fn machine_identity_hash_covers_the_owned_regular_file() {
    use std::os::unix::fs::{PermissionsExt, symlink};

    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("vm")).unwrap();
    let path = root.path().join("vm/uefi-vars.fd");
    std::fs::write(&path, b"owned machine state").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let original = machine_state(root.path()).unwrap();
    std::fs::write(&path, b"changed machine state").unwrap();
    assert_ne!(original, machine_state(root.path()).unwrap());
    std::fs::remove_file(&path).unwrap();
    symlink("../../foreign", &path).unwrap();
    assert!(machine_state(root.path()).is_err());
}
