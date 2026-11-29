//! Backup calls with a fixed password, and reading or rewriting a backup the way the `age`
//! command line tool would.

use std::io::{Read, Write};
use std::iter;
use std::path::Path;

use age::secrecy::SecretString;
use cm_client::Client;
use cm_model::BackupPassword;
use cm_proto::method;
use cm_proto::{ApiError, BackupCreated, BackupSummary, CreateBackup, OpenBackup, RestoreReport};
use serde_json::Value;

pub const PASSWORD: &str = "correct horse battery staple";

/// Cheap enough for tests; real backups use a far higher one.
const WORK_FACTOR: u8 = 10;

pub fn password(text: &str) -> BackupPassword {
    BackupPassword::from(text.to_owned())
}

pub fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

pub async fn create(client: &Client, path: &Path) -> Result<BackupCreated, ApiError> {
    create_with(client, path, PASSWORD, false).await
}

pub async fn create_with(
    client: &Client,
    path: &Path,
    secret: &str,
    overwrite: bool,
) -> Result<BackupCreated, ApiError> {
    client
        .call::<method::BackupCreate>(CreateBackup {
            path: text(path),
            password: password(secret),
            overwrite,
        })
        .await
}

pub async fn inspect(
    client: &Client,
    path: &Path,
    secret: &str,
) -> Result<BackupSummary, ApiError> {
    client
        .call::<method::BackupInspect>(OpenBackup {
            path: text(path),
            password: password(secret),
        })
        .await
}

pub async fn restore(client: &Client, path: &Path) -> Result<RestoreReport, ApiError> {
    restore_with(client, path, PASSWORD).await
}

pub async fn restore_with(
    client: &Client,
    path: &Path,
    secret: &str,
) -> Result<RestoreReport, ApiError> {
    client
        .call::<method::BackupRestore>(OpenBackup {
            path: text(path),
            password: password(secret),
        })
        .await
}

/// The JSON inside a backup, decrypted with nothing but the age crate.
pub fn decrypt(path: &Path, secret: &str) -> Value {
    let sealed = std::fs::read(path).unwrap();
    let decryptor = age::Decryptor::new(&sealed[..]).unwrap();
    assert!(decryptor.is_scrypt(), "the backup is password-protected");
    let identity = age::scrypt::Identity::new(SecretString::from(secret.to_owned()));
    let mut reader = decryptor
        .decrypt(iter::once(&identity as &dyn age::Identity))
        .unwrap();
    let mut json = Vec::new();
    reader.read_to_end(&mut json).unwrap();
    serde_json::from_slice(&json).unwrap()
}

/// Writes `contents` as a backup protected by `secret`.
pub fn encrypt(path: &Path, contents: &Value, secret: &str) {
    let mut recipient = age::scrypt::Recipient::new(SecretString::from(secret.to_owned()));
    recipient.set_work_factor(WORK_FACTOR);
    let encryptor =
        age::Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient)).unwrap();
    let mut sealed = Vec::new();
    let mut writer = encryptor.wrap_output(&mut sealed).unwrap();
    writer
        .write_all(&serde_json::to_vec(contents).unwrap())
        .unwrap();
    writer.finish().unwrap();
    std::fs::write(path, sealed).unwrap();
}

/// Rewrites what a backup holds, keeping it validly encrypted.
pub fn rewrite(path: &Path, change: impl FnOnce(&mut Value)) {
    let mut contents = decrypt(path, PASSWORD);
    change(&mut contents);
    encrypt(path, &contents, PASSWORD);
}
