//! Password encryption in the age format (scrypt recipient), so `age --decrypt` can open a
//! backup too.

use std::io::{Read, Write};
use std::iter;

use age::{DecryptError, Decryptor, Encryptor};
use cm_model::BackupPassword;
use zeroize::Zeroizing;

use super::error::{BackupError, Damage};

/// scrypt work factor for new backups: N = 2^18 takes about a third of a second and 256 MiB on
/// Apple silicon. Fixed rather than tuned to each Mac, so a backup opens on any of them.
pub(crate) const WORK_FACTOR: u8 = 18;
/// The most work a backup may ask for when opened (1 GiB), so a crafted file can't make the
/// daemon spend minutes or gigabytes.
const MAX_WORK_FACTOR: u8 = 20;
/// age's header and per-chunk tags: a generous allowance for the encrypted size.
const OVERHEAD: usize = 4096;

/// Encrypts `plaintext` with `password`. The work factor is kept within what [`open`]
/// accepts, so no backup is ever written that could not be opened again.
pub(super) fn seal(
    plaintext: &[u8],
    password: &BackupPassword,
    work_factor: u8,
) -> Result<Vec<u8>, BackupError> {
    let mut recipient = age::scrypt::Recipient::new(password.secret().clone());
    recipient.set_work_factor(work_factor.clamp(1, MAX_WORK_FACTOR));
    let encryptor = Encryptor::with_recipients(iter::once(&recipient as &dyn age::Recipient))
        .map_err(BackupError::Encrypt)?;
    let mut sealed = Vec::with_capacity(plaintext.len() + OVERHEAD);
    let mut writer = encryptor
        .wrap_output(&mut sealed)
        .map_err(|error| BackupError::Encrypt(error.into()))?;
    writer
        .write_all(plaintext)
        .and_then(|()| writer.finish().map(drop))
        .map_err(|error| BackupError::Encrypt(error.into()))?;
    Ok(sealed)
}

/// Decrypts a backup, reading at most `max_len` bytes of plaintext.
pub(super) fn open(
    sealed: &[u8],
    password: &BackupPassword,
    max_len: u64,
) -> Result<Zeroizing<Vec<u8>>, BackupError> {
    let decryptor = Decryptor::new(sealed).map_err(classify)?;
    if !decryptor.is_scrypt() {
        return Err(BackupError::Corrupt(Damage::NotPasswordProtected));
    }
    let mut identity = age::scrypt::Identity::new(password.secret().clone());
    identity.set_max_work_factor(MAX_WORK_FACTOR);
    let reader = decryptor
        .decrypt(iter::once(&identity as &dyn age::Identity))
        .map_err(classify)?;
    let mut plaintext = Zeroizing::new(Vec::new());
    reader
        .take(max_len + 1)
        .read_to_end(&mut plaintext)
        .map_err(|error| BackupError::Corrupt(Damage::Contents(error)))?;
    if plaintext.len() as u64 > max_len {
        return Err(BackupError::Corrupt(Damage::TooLarge));
    }
    Ok(plaintext)
}

fn classify(error: DecryptError) -> BackupError {
    match error {
        // With a password recipient, only unwrapping the file key with the wrong key fails
        // this way.
        DecryptError::DecryptionFailed => BackupError::WrongPassword,
        // Our backups never ask for this much; a newer version might.
        DecryptError::ExcessiveWork { required, .. } => BackupError::Unsupported {
            format: "age-scrypt".to_owned(),
            version: u32::from(required),
        },
        other => BackupError::Corrupt(Damage::Header(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: u8 = 4;

    fn password(text: &str) -> BackupPassword {
        BackupPassword::from(text.to_owned())
    }

    #[test]
    fn round_trips_and_tells_a_wrong_password_from_damage() {
        let right = password("correct horse battery");
        let sealed = seal(b"{\"a\":1}", &right, FAST).unwrap();
        assert!(sealed.starts_with(b"age-encryption.org/v1\n-> scrypt "));
        assert_eq!(
            open(&sealed, &right, 1024).unwrap().as_slice(),
            b"{\"a\":1}"
        );

        assert!(matches!(
            open(&sealed, &password("wrong horse battery"), 1024),
            Err(BackupError::WrongPassword)
        ));
        let truncated = &sealed[..sealed.len() - 5];
        assert!(matches!(
            open(truncated, &right, 1024),
            Err(BackupError::Corrupt(_))
        ));
        let mut altered = sealed.clone();
        let last = altered.len() - 1;
        altered[last] ^= 1;
        assert!(matches!(
            open(&altered, &right, 1024),
            Err(BackupError::Corrupt(_))
        ));
        assert!(matches!(
            open(b"not an age file", &right, 1024),
            Err(BackupError::Corrupt(_))
        ));
        assert!(matches!(
            open(&sealed, &right, 3),
            Err(BackupError::Corrupt(Damage::TooLarge))
        ));
    }

    #[test]
    fn refuses_files_that_demand_too_much_work() {
        let right = password("correct horse battery");
        let cheap = seal(b"{}", &right, FAST).unwrap();
        // Encrypting at that cost would take seconds, and the cost is checked before anything
        // else, so relabelling a cheap file's header is enough.
        let label = format!(" {FAST}\n").into_bytes();
        let at = cheap
            .windows(label.len())
            .position(|window| window == label)
            .unwrap();
        let mut costly = cheap[..at].to_vec();
        costly.extend_from_slice(format!(" {}\n", MAX_WORK_FACTOR + 1).as_bytes());
        costly.extend_from_slice(&cheap[at + label.len()..]);
        assert!(matches!(
            open(&costly, &right, 1024),
            Err(BackupError::Unsupported { .. })
        ));
    }

    #[test]
    fn keeps_the_work_factor_within_what_can_be_opened() {
        let right = password("correct horse battery");
        let sealed = seal(b"{}", &right, 0).unwrap();
        assert!(String::from_utf8_lossy(&sealed).contains(" 1\n"));
        assert!(open(&sealed, &right, 1024).is_ok());
    }
}
