//! What the protected record says about a requester's helper, and when an existing account
//! may be used because of it.

use std::io;

use super::Refusal;
use super::belongs_to;
use crate::s4u_policy::SYSTEM;

/// The comment every finished helper carries.
pub(crate) const COMMENT: &str =
    "Runs Claude Manager's Linux for one Windows user. Managed by Claude Manager.";
const PENDING: &str = "pending:";
const NONCE_BYTES: usize = 16;

/// A requester's entry in the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RecordValue {
    /// The SID of its finished helper.
    Helper(String),
    /// Creation started with this nonce, which the new account carries in its comment until
    /// the record holds its SID.
    Pending(String),
}

/// A record value read back, if it is one this service writes.
pub(crate) fn parse_record(value: &str, machine: &str) -> Option<RecordValue> {
    match value.strip_prefix(PENDING) {
        Some(nonce) => is_nonce(nonce).then(|| RecordValue::Pending(nonce.to_owned())),
        None => belongs_to(value, machine).then(|| RecordValue::Helper(value.to_owned())),
    }
}

pub(crate) fn pending_value(nonce: &str) -> String {
    format!("{PENDING}{nonce}")
}

/// A fresh nonce from `fill`, which must be the OS CSPRNG outside tests.
pub(crate) fn nonce(mut fill: impl FnMut(&mut [u8]) -> io::Result<()>) -> io::Result<String> {
    let mut bytes = [0u8; NONCE_BYTES];
    fill(&mut bytes)?;
    if bytes.iter().all(|byte| *byte == bytes[0]) {
        return Err(io::Error::other("the helper nonce is not random"));
    }
    Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn is_nonce(value: &str) -> bool {
    value.len() == NONCE_BYTES * 2
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The comment an account carries between its creation and its record.
pub(crate) fn pending_comment(nonce: &str) -> String {
    format!("{COMMENT} {PENDING}{nonce}")
}

/// After a start stopped between creating the account and recording it, the account is ours
/// only when its comment carries the exact nonce recorded before it was created; nobody else
/// can read that nonce before the account exists.
pub(crate) fn adopts_pending(nonce: &str, comment: &str) -> Result<(), Refusal> {
    if is_nonce(nonce) && comment == pending_comment(nonce) {
        Ok(())
    } else {
        Err(Refusal::NameTaken)
    }
}

/// What the SID recorded for a requester turned out to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Recorded {
    /// A user account of this computer.
    LocalUser,
    /// Windows no longer knows it: someone deleted the account.
    Deleted,
    /// Something else, such as a group or another domain's account.
    Other,
}

const SID_TYPE_USER: i32 = 1;
const SID_TYPE_DELETED_ACCOUNT: i32 = 6;
const SID_TYPE_UNKNOWN: i32 = 8;

/// The recorded SID as Windows resolved it (`SID_NAME_USE`); `is_local` says it is an account
/// of this computer's domain and name.
pub(crate) fn recorded_state(kind: i32, is_local: bool) -> Recorded {
    match kind {
        SID_TYPE_USER if is_local => Recorded::LocalUser,
        SID_TYPE_DELETED_ACCOUNT | SID_TYPE_UNKNOWN => Recorded::Deleted,
        _ => Recorded::Other,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plan {
    Reuse,
    Create,
}

/// An existing account is used only when the protected record names its SID.
pub(crate) fn plan(recorded: Recorded) -> Result<Plan, Refusal> {
    match recorded {
        Recorded::LocalUser => Ok(Plan::Reuse),
        Recorded::Deleted => Ok(Plan::Create),
        Recorded::Other => Err(Refusal::Record),
    }
}

/// Creating under the derived name found it taken. Whoever made that account, the record
/// doesn't name it, so it is never adopted.
pub(crate) fn created(is_name_taken: bool) -> Result<(), Refusal> {
    if is_name_taken {
        Err(Refusal::NameTaken)
    } else {
        Ok(())
    }
}

/// One entry of a registry key's DACL.
#[derive(Debug, Clone)]
pub(crate) struct KeyAce {
    pub(crate) kind: u8,
    pub(crate) sid: String,
    pub(crate) mask: u32,
}

const ACCESS_DENIED_ACE_TYPE: u8 = 1;
const KEY_SET_VALUE: u32 = 0x0002;
const KEY_CREATE_SUB_KEY: u32 = 0x0004;
const KEY_CREATE_LINK: u32 = 0x0020;
const DELETE: u32 = 0x0001_0000;
const WRITE_DAC: u32 = 0x0004_0000;
const WRITE_OWNER: u32 = 0x0008_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_ALL: u32 = 0x1000_0000;
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
const KEY_WRITES: u32 = KEY_SET_VALUE
    | KEY_CREATE_SUB_KEY
    | KEY_CREATE_LINK
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER
    | GENERIC_WRITE
    | GENERIC_ALL
    | MAXIMUM_ALLOWED;

const ADMINISTRATORS: &str = "S-1-5-32-544";

/// The record key and its parent are trusted only when SYSTEM owns them and nobody else may
/// change what they say. Administrators may delete them whole, which the uninstaller does: a
/// missing record only makes existing helpers unusable (a name clash), never adopted.
pub(crate) fn is_protected_key(owner: &str, entries: &[KeyAce]) -> bool {
    owner == SYSTEM
        && entries.iter().all(|entry| {
            let forbidden = if entry.sid == ADMINISTRATORS {
                KEY_WRITES & !DELETE
            } else {
                KEY_WRITES
            };
            entry.kind == ACCESS_DENIED_ACE_TYPE
                || entry.sid == SYSTEM
                || entry.mask & forbidden == 0
        })
}

/// The record's parent key (`SOFTWARE\ClaudeManager`) is shared with the runtime's other
/// settings, which administrators may change. Administrators are trusted, so it only must be
/// owned by SYSTEM or administrators and changeable by nobody else.
pub(crate) fn is_trusted_parent_key(owner: &str, entries: &[KeyAce]) -> bool {
    (owner == SYSTEM || owner == ADMINISTRATORS)
        && entries.iter().all(|entry| {
            entry.kind == ACCESS_DENIED_ACE_TYPE
                || entry.sid == SYSTEM
                || entry.sid == ADMINISTRATORS
                || entry.mask & KEY_WRITES == 0
        })
}

/// The DACL of the record key, and of its parent when the service creates it: SYSTEM
/// changes them; administrators may read them and delete them (`KEY_READ | DELETE`).
pub(crate) const RECORD_SDDL: &str = "O:SYG:SYD:P(A;;KA;;;SY)(A;;0x30019;;;BA)";

#[cfg(test)]
mod tests {
    use super::*;

    const MACHINE: &str = "S-1-5-21-100-200-300";
    const NONCE: &str = "00112233445566778899aabbccddeeff";

    #[test]
    fn record_values_are_a_local_helper_sid_or_a_pending_nonce() {
        let helper = "S-1-5-21-100-200-300-1009";
        assert_eq!(
            parse_record(helper, MACHINE),
            Some(RecordValue::Helper(helper.to_owned()))
        );
        assert_eq!(
            parse_record(&pending_value(NONCE), MACHINE),
            Some(RecordValue::Pending(NONCE.to_owned()))
        );
        for value in [
            "S-1-5-21-7-8-9-1105",
            "S-1-12-1-11-22-33-44",
            "S-1-5-21-100-200-300",
            "S-1-5-21-100-200-300-1009-1",
            "S-1-5-32-544",
            "",
            "pending:",
            "pending:00112233445566778899AABBCCDDEEFF",
            "pending:00112233445566778899aabbccddeef",
            "pending:00112233445566778899aabbccddeeff0",
            "pending:S-1-5-21-100-200-300-1009",
        ] {
            assert_eq!(parse_record(value, MACHINE), None, "{value}");
        }
    }

    #[test]
    fn nonces_are_random_hex_and_refuse_a_stuck_source() {
        let mut next = 0u8;
        let nonce = nonce(|bytes: &mut [u8]| {
            for byte in bytes {
                *byte = next;
                next = next.wrapping_add(17);
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(nonce, "00112233445566778899aabbccddeeff");
        assert!(is_nonce(&nonce));
        assert!(
            super::nonce(|bytes: &mut [u8]| {
                bytes.fill(7);
                Ok(())
            })
            .is_err()
        );
        assert!(super::nonce(|_: &mut [u8]| Err(io::Error::other("none"))).is_err());
    }

    #[test]
    fn a_pending_account_is_adopted_only_with_its_exact_nonce() {
        assert_eq!(adopts_pending(NONCE, &pending_comment(NONCE)), Ok(()));
        for comment in [
            COMMENT.to_owned(),
            String::new(),
            pending_comment("ffeeddccbbaa99887766554433221100"),
            format!("{} ", pending_comment(NONCE)),
            pending_comment(NONCE).to_uppercase(),
            NONCE.to_owned(),
        ] {
            assert_eq!(
                adopts_pending(NONCE, &comment),
                Err(Refusal::NameTaken),
                "{comment}"
            );
        }
        assert_eq!(
            adopts_pending("", &pending_comment("")),
            Err(Refusal::NameTaken)
        );
        assert!(pending_comment(NONCE).len() <= 256);
    }

    #[test]
    fn only_a_recorded_local_user_is_reused_and_deleted_sids_are_replaced() {
        assert_eq!(recorded_state(SID_TYPE_USER, true), Recorded::LocalUser);
        assert_eq!(recorded_state(SID_TYPE_USER, false), Recorded::Other);
        for gone in [SID_TYPE_DELETED_ACCOUNT, SID_TYPE_UNKNOWN] {
            assert_eq!(recorded_state(gone, true), Recorded::Deleted);
            assert_eq!(recorded_state(gone, false), Recorded::Deleted);
        }
        for other in [2, 3, 4, 5, 7, 9, 10, 11] {
            assert_eq!(recorded_state(other, true), Recorded::Other, "{other}");
        }
        assert_eq!(plan(Recorded::LocalUser), Ok(Plan::Reuse));
        assert_eq!(plan(Recorded::Deleted), Ok(Plan::Create));
        assert_eq!(plan(Recorded::Other), Err(Refusal::Record));
        assert_eq!(created(false), Ok(()));
        assert_eq!(created(true), Err(Refusal::NameTaken));
    }

    fn ace(kind: u8, sid: &str, mask: u32) -> KeyAce {
        KeyAce {
            kind,
            sid: sid.to_owned(),
            mask,
        }
    }

    #[test]
    fn record_keys_are_trusted_only_when_nobody_but_system_can_change_them() {
        let ours = [
            ace(0, SYSTEM, 0x000f_003f),
            ace(0, ADMINISTRATORS, 0x0003_0019),
        ];
        assert!(is_protected_key(SYSTEM, &ours));
        assert!(!is_protected_key(ADMINISTRATORS, &ours));
        let mut deleting = ours.to_vec();
        deleting.push(ace(0, "S-1-5-32-545", DELETE));
        assert!(!is_protected_key(SYSTEM, &deleting));
        for mask in [
            KEY_SET_VALUE,
            KEY_CREATE_SUB_KEY,
            KEY_CREATE_LINK,
            DELETE,
            WRITE_DAC,
            WRITE_OWNER,
            GENERIC_WRITE,
            GENERIC_ALL,
            MAXIMUM_ALLOWED,
        ] {
            for sid in [
                ADMINISTRATORS,
                "S-1-5-32-545",
                "S-1-1-0",
                "S-1-5-21-7-8-9-1105",
            ] {
                if sid == ADMINISTRATORS && mask == DELETE {
                    continue;
                }
                let mut entries = ours.to_vec();
                entries.push(ace(0, sid, mask));
                assert!(!is_protected_key(SYSTEM, &entries), "{sid} {mask:x}");
                entries.last_mut().unwrap().kind = 5;
                assert!(!is_protected_key(SYSTEM, &entries), "{sid} {mask:x}");
            }
        }
        let mut denied = ours.to_vec();
        denied.push(ace(1, "S-1-1-0", GENERIC_ALL));
        assert!(is_protected_key(SYSTEM, &denied));
    }

    #[test]
    fn the_parent_key_may_be_changed_by_administrators_but_nobody_else() {
        let installed = [
            ace(0, SYSTEM, 0x000f_003f),
            ace(0, ADMINISTRATORS, 0x000f_003f),
        ];
        assert!(is_trusted_parent_key(SYSTEM, &installed));
        assert!(is_trusted_parent_key(ADMINISTRATORS, &installed));
        assert!(!is_trusted_parent_key("S-1-5-21-7-8-9-1105", &installed));
        let ours = [
            ace(0, SYSTEM, 0x000f_003f),
            ace(0, ADMINISTRATORS, 0x0003_0019),
        ];
        assert!(is_trusted_parent_key(SYSTEM, &ours));
        for sid in [
            "S-1-5-32-545",
            "S-1-1-0",
            "S-1-5-11",
            "S-1-3-0",
            "S-1-5-21-7-8-9-1105",
        ] {
            for mask in [
                KEY_SET_VALUE,
                KEY_CREATE_SUB_KEY,
                KEY_CREATE_LINK,
                DELETE,
                WRITE_DAC,
                GENERIC_ALL,
            ] {
                let mut entries = installed.to_vec();
                entries.push(ace(0, sid, mask));
                assert!(!is_trusted_parent_key(SYSTEM, &entries), "{sid} {mask:x}");
            }
            let mut reading = installed.to_vec();
            reading.push(ace(0, sid, 0x0002_0019));
            assert!(is_trusted_parent_key(SYSTEM, &reading), "{sid}");
        }
    }

    #[test]
    fn the_record_is_created_with_exactly_the_access_it_is_checked_for() {
        assert_eq!(RECORD_SDDL, "O:SYG:SYD:P(A;;KA;;;SY)(A;;0x30019;;;BA)");
        let key_read = 0x0002_0019;
        let created = [
            ace(0, SYSTEM, 0x000f_003f),
            ace(0, ADMINISTRATORS, key_read | DELETE),
        ];
        assert!(is_protected_key(SYSTEM, &created));
    }
}
