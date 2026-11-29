use super::super::super::Result;
use super::super::super::protocol::ensure;
use cm_model::InstanceId;
use serde::Deserialize;
use serde_json::Value;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;

pub(super) const REQUEST: &str = "fingerprint-native-input-request.json";
pub(super) const CONTROL: &str = "native-input-control.json";
const MAX_FILE: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    pub(super) version: u8,
    pub(super) timeout_seconds: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Control {
    pub(super) version: u8,
    pub(super) account: InstanceId,
    pub(super) phase: u8,
    pub(super) id: u64,
    pub(super) op: String,
    pub(super) width: Option<u32>,
    pub(super) height: Option<u32>,
    pub(super) left: Option<u32>,
    pub(super) top: Option<u32>,
}

pub(super) fn verify_directory(root: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(root)?;
    ensure(
        metadata.is_dir()
            && root.canonicalize()? == root
            && metadata.mode() & 0o077 == 0
            && metadata.uid() == nix::unistd::geteuid().as_raw(),
        "native input requires its private owned output directory",
    )
}

pub(super) fn read(root: &Path, name: &str) -> Result<Option<Vec<u8>>> {
    ensure(
        Path::new(name).components().count() == 1 && !name.starts_with('.'),
        "native input filenames must be fixed output children",
    )?;
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(root.join(name))
    {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let before = file.metadata()?;
    ensure(
        before.is_file()
            && before.nlink() == 1
            && before.mode() & 0o7777 == 0o600
            && before.uid() == nix::unistd::geteuid().as_raw()
            && before.len() > 0
            && before.len() <= MAX_FILE as u64,
        "native input files must be private owned bounded regular files",
    )?;
    let mut bytes = Vec::new();
    (&file).take(MAX_FILE as u64 + 1).read_to_end(&mut bytes)?;
    let after = file.metadata()?;
    let stamp = |value: &fs::Metadata| {
        (
            value.dev(),
            value.ino(),
            value.size(),
            value.mode(),
            value.nlink(),
            value.mtime(),
            value.mtime_nsec(),
            value.ctime(),
            value.ctime_nsec(),
        )
    };
    ensure(
        bytes.len() <= MAX_FILE
            && bytes.len() as u64 == before.len()
            && stamp(&before) == stamp(&after),
        "native input file changed during read",
    )?;
    Ok(Some(bytes))
}

pub(super) fn request(root: &Path) -> Result<Option<Request>> {
    verify_directory(root)?;
    let Some(bytes) = read(root, REQUEST)? else {
        return Ok(None);
    };
    ensure(
        bytes.len() <= 4096,
        "native input request exceeds its schema bound",
    )?;
    let request: Request = serde_json::from_slice(&bytes)?;
    ensure(
        request.version == 1 && (120..=1200).contains(&request.timeout_seconds),
        "native input request version or timeout is invalid",
    )?;
    Ok(Some(request))
}

pub(super) fn control(
    root: &Path,
    account: InstanceId,
    phase: u8,
    last: u64,
) -> Result<Option<Control>> {
    let Some(bytes) = read(root, CONTROL)? else {
        return Ok(None);
    };
    ensure(
        bytes.len() <= 4096,
        "native input control exceeds its schema bound",
    )?;
    let control: Control = serde_json::from_slice(&bytes)?;
    ensure(
        control.version == 1
            && control.id > 0
            && matches!(control.op.as_str(), "resize" | "snapshot" | "finish"),
        "invalid native input control schema",
    )?;
    if control.op == "resize" {
        ensure(
            control.width.is_some_and(|v| (500..=2200).contains(&v))
                && control.height.is_some_and(|v| (500..=1600).contains(&v)),
            "native input resize exceeds its bounds",
        )?;
        ensure(
            matches!((control.left, control.top), (None, None))
                || control.left.is_some_and(|value| value <= 1600)
                    && control
                        .top
                        .is_some_and(|value| (32..=1200).contains(&value)),
            "native input position requires two bounded coordinates",
        )?;
    } else {
        ensure(
            control.width.is_none()
                && control.height.is_none()
                && control.left.is_none()
                && control.top.is_none(),
            "only native resize accepts dimensions or position",
        )?;
    }
    if control.account != account || control.phase != phase || control.id == last {
        return Ok(None);
    }
    ensure(control.id > last, "native input control ID regressed")?;
    Ok(Some(control))
}

pub(super) fn write(root: &Path, name: &str, value: &Value) -> Result<()> {
    verify_directory(root)?;
    let _existing = read(root, name)?;
    let bytes = serde_json::to_vec_pretty(value)?;
    ensure(
        bytes.len() <= MAX_FILE,
        "native input observation exceeds its bound",
    )?;
    let nonce = InstanceId::generate().as_uuid().simple().to_string();
    let temporary = root.join(format!(".native-input-{nonce}.tmp"));
    let outcome = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, root.join(name))?;
        Ok(())
    })();
    if outcome.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::{PermissionsExt, symlink};

    fn private_directory() -> tempfile::TempDir {
        let directory = tempfile::tempdir_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        directory
    }

    fn put(root: &Path, name: &str, value: &Value) {
        write(root, name, value).unwrap();
    }

    #[test]
    fn only_explicit_private_request_enables_native_input() {
        let root = private_directory();
        assert!(request(root.path()).unwrap().is_none());
        put(
            root.path(),
            REQUEST,
            &json!({"version":1,"timeoutSeconds":120}),
        );
        assert_eq!(request(root.path()).unwrap().unwrap().timeout_seconds, 120);
        put(
            root.path(),
            REQUEST,
            &json!({"version":1,"timeoutSeconds":119}),
        );
        assert!(request(root.path()).is_err());
        put(
            root.path(),
            REQUEST,
            &json!({"version":1,"timeoutSeconds":1200,"script":"no"}),
        );
        assert!(request(root.path()).is_err());
    }

    #[test]
    fn refuses_symlinks_hardlinks_and_public_files() {
        let root = private_directory();
        put(root.path(), "owned.json", &json!({"owned":true}));
        symlink(
            root.path().join("owned.json"),
            root.path().join("link.json"),
        )
        .unwrap();
        assert!(read(root.path(), "link.json").is_err());
        fs::hard_link(
            root.path().join("owned.json"),
            root.path().join("hard.json"),
        )
        .unwrap();
        assert!(read(root.path(), "owned.json").is_err());
        put(root.path(), "public.json", &json!(true));
        fs::set_permissions(
            root.path().join("public.json"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
        assert!(read(root.path(), "public.json").is_err());
    }

    #[test]
    fn controls_are_account_scoped_monotonic_and_bounded() {
        let root = private_directory();
        let account = InstanceId::generate();
        let mut value = json!({"version":1,"account":account,"phase":1,"id":3,"op":"resize","width":900,"height":700});
        put(root.path(), CONTROL, &value);
        assert!(control(root.path(), account, 1, 2).unwrap().is_some());
        assert!(control(root.path(), account, 1, 3).unwrap().is_none());
        assert!(control(root.path(), account, 1, 4).is_err());
        assert!(
            control(root.path(), InstanceId::generate(), 1, 0)
                .unwrap()
                .is_none()
        );
        value["width"] = json!(2201);
        put(root.path(), CONTROL, &value);
        assert!(control(root.path(), account, 1, 0).is_err());
        value = json!({"version":1,"account":account,"phase":1,"id":4,"op":"finish","width":900});
        put(root.path(), CONTROL, &value);
        assert!(control(root.path(), account, 1, 0).is_err());
        value = json!({"version":1,"account":account,"phase":1,"id":5,"op":"resize",
            "width":900,"height":700,"left":200,"top":120});
        put(root.path(), CONTROL, &value);
        assert_eq!(
            control(root.path(), account, 1, 0).unwrap().unwrap().left,
            Some(200)
        );
        value["top"] = Value::Null;
        put(root.path(), CONTROL, &value);
        assert!(control(root.path(), account, 1, 0).is_err());
        value["top"] = json!(120);
        value["left"] = json!(1601);
        put(root.path(), CONTROL, &value);
        assert!(control(root.path(), account, 1, 0).is_err());
    }
}
