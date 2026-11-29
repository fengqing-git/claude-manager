//! The hidden local account that runs Linux for a domain or Microsoft Entra ID user: who gets
//! one, what it is called, its password, and what it may be.
//!
//! S4U can only log on accounts of this computer, so a user who signs in with a work account
//! gets one helper account of their own. The runtime service records which helper belongs to
//! which user in a key only SYSTEM can change (`record`), and never takes over an account just
//! because its name matches.

use std::io;

use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use crate::s4u_policy::{BATCH, ENABLED, NETWORK, TokenGroup, USERS, is_user_sid};

mod failure;
mod record;

#[cfg(windows)]
pub(crate) use failure::{is_policy_error, is_policy_logon};
#[cfg(windows)]
pub(crate) use record::*;

/// SAM account names hold at most 20 characters.
pub(crate) const MAX_NAME: usize = 20;
pub(crate) const PREFIX: &str = "cmlinux-";
/// No minimum-length policy can ask for more (128 is the largest Windows allows).
pub(crate) const PASSWORD_LENGTH: usize = 128;
const NAME_ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
/// 64 symbols, so each random byte maps to one without bias.
const PASSWORD_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
const PASSWORD_ATTEMPTS: usize = 32;

pub(crate) const UF_SCRIPT: u32 = 0x0001;
pub(crate) const UF_LOCKOUT: u32 = 0x0010;
pub(crate) const UF_PASSWD_CANT_CHANGE: u32 = 0x0040;
pub(crate) const UF_NORMAL_ACCOUNT: u32 = 0x0200;
pub(crate) const UF_DONT_EXPIRE_PASSWD: u32 = 0x0001_0000;
pub(crate) const UF_NOT_DELEGATED: u32 = 0x0010_0000;
/// Flags every helper keeps: its password never expires, nobody changes it, and no service may
/// act as the helper elsewhere.
pub(crate) const REQUIRED_FLAGS: u32 = UF_SCRIPT
    | UF_NORMAL_ACCOUNT
    | UF_PASSWD_CANT_CHANGE
    | UF_DONT_EXPIRE_PASSWD
    | UF_NOT_DELEGATED;
pub(crate) const USER_PRIV_USER: u32 = 1;

const BUILTIN: &str = "S-1-5-32-";
const ADMINISTRATORS: &str = "S-1-5-32-544";
/// "Local account and member of Administrators group".
const LOCAL_ADMINISTRATOR: &str = "S-1-5-114";
const VER_NT_DOMAIN_CONTROLLER: u8 = 2;

/// The rights a helper holds: it signs in only as the batch job Linux starts with, never at
/// the console, through Remote Desktop, over the network or as a service.
pub(crate) const SIGN_IN_RIGHTS: [&str; 5] = [
    "SeBatchLogonRight",
    "SeDenyInteractiveLogonRight",
    "SeDenyRemoteInteractiveLogonRight",
    "SeDenyNetworkLogonRight",
    "SeDenyServiceLogonRight",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Requester {
    /// An account of this computer, which keeps its own S4U logon.
    Local,
    /// An Active Directory or Microsoft Entra ID account, which S4U cannot log on here.
    Helper,
}

/// How the requester is logged on for Linux; `None` for SIDs no person signs in with.
/// `machine` is this computer's account domain SID (`S-1-5-21-a-b-c`).
pub(crate) fn requester(sid: &str, machine: &str) -> Option<Requester> {
    if !is_user_sid(sid) || !is_machine_domain(machine) {
        return None;
    }
    Some(if belongs_to(sid, machine) {
        Requester::Local
    } else {
        Requester::Helper
    })
}

fn is_machine_domain(sid: &str) -> bool {
    sid.strip_prefix("S-1-5-21-").is_some_and(|rest| {
        rest.split('-').count() == 3
            && rest
                .split('-')
                .all(|part| part.parse::<u32>().is_ok_and(|n| n.to_string() == part))
    })
}

/// Whether `sid` is an account of the `machine` domain.
pub(crate) fn belongs_to(sid: &str, machine: &str) -> bool {
    is_user_sid(sid)
        && is_machine_domain(machine)
        && sid
            .strip_prefix(machine)
            .and_then(|rest| rest.strip_prefix('-'))
            .is_some_and(|rid| !rid.contains('-'))
}

/// On a domain controller the machine's accounts are the domain's, and creating one would make
/// an Active Directory account, so no helper is ever made there.
pub(crate) fn admits_platform(product_type: u8) -> Result<(), Refusal> {
    if product_type == VER_NT_DOMAIN_CONTROLLER {
        Err(Refusal::DomainController)
    } else {
        Ok(())
    }
}

/// The helper's name for `requester`: always the same for one user, and different users get
/// different names (60 hash bits; a clash fails closed instead of sharing an account).
pub(crate) fn name(requester: &str) -> String {
    let digest = Sha256::digest(format!("ClaudeManager.Linux.Helper:v1:{requester}").as_bytes());
    let mut head = [0u8; 8];
    head.copy_from_slice(&digest[..8]);
    let bits = u64::from_be_bytes(head);
    let mut name = String::with_capacity(MAX_NAME);
    name.push_str(PREFIX);
    for index in 0..MAX_NAME - PREFIX.len() {
        let shift = 64 - 5 * (index + 1);
        name.push(char::from(NAME_ALPHABET[((bits >> shift) & 31) as usize]));
    }
    name
}

/// A NUL-terminated UTF-16 password from `fill`, which must be the OS CSPRNG outside tests.
/// It has upper and lower case letters, digits and a symbol, so complexity rules accept it,
/// and never contains the account name. Every buffer is allocated once at its final size, so
/// no partial copy is left behind unzeroed.
pub(crate) fn password(
    name: &str,
    mut fill: impl FnMut(&mut [u8]) -> io::Result<()>,
) -> io::Result<Zeroizing<Vec<u16>>> {
    let lower = name.to_ascii_lowercase();
    for _ in 0..PASSWORD_ATTEMPTS {
        let mut random = Zeroizing::new([0u8; PASSWORD_LENGTH]);
        fill(&mut random[..])?;
        let mut text = Zeroizing::new(String::with_capacity(PASSWORD_LENGTH));
        for byte in random.iter() {
            text.push(char::from(PASSWORD_ALPHABET[usize::from(byte & 63)]));
        }
        let mut folded = Zeroizing::new(String::with_capacity(PASSWORD_LENGTH));
        folded.push_str(&text);
        folded.make_ascii_lowercase();
        let classes = [
            text.chars().any(|c| c.is_ascii_uppercase()),
            text.chars().any(|c| c.is_ascii_lowercase()),
            text.chars().any(|c| c.is_ascii_digit()),
            text.chars().any(|c| !c.is_ascii_alphanumeric()),
        ];
        if classes.iter().all(|has| *has) && !folded.contains(&lower) {
            let mut wide = Zeroizing::new(Vec::with_capacity(PASSWORD_LENGTH + 1));
            wide.extend(text.encode_utf16());
            wide.push(0);
            return Ok(wide);
        }
    }
    Err(io::Error::other(
        "could not generate a helper account password",
    ))
}

/// Why a helper account is not used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refusal {
    #[error("the recorded helper account is not a user of this computer")]
    Record,
    #[error("an account with the helper's name exists that this service did not record")]
    NameTaken,
    #[error("the helper account is not a plain user of this computer")]
    Privileged,
    #[error("helper accounts are never made on a domain controller")]
    DomainController,
}

impl From<Refusal> for io::Error {
    fn from(refusal: Refusal) -> Self {
        io::Error::new(io::ErrorKind::PermissionDenied, refusal)
    }
}

/// The flags to set on a helper found with `current`: the required ones added, and a lockout
/// that failed password guesses caused cleared (nobody knows the password). A disabled
/// account stays disabled.
pub(crate) fn repaired_flags(current: u32) -> u32 {
    (current | REQUIRED_FLAGS) & !UF_LOCKOUT
}

pub(crate) fn admits_privilege(privilege: u32) -> Result<(), Refusal> {
    if privilege == USER_PRIV_USER {
        Ok(())
    } else {
        Err(Refusal::Privileged)
    }
}

/// The local groups the helper itself was put in (`NetUserGetLocalGroups` without indirect
/// ones): Users is the only built-in group allowed. The restricted token would keep any other
/// group deny-only, but a helper someone put there is refused rather than trusted. Groups that
/// reach the token only through Everyone, Authenticated Users or BATCH, such as Remote Desktop
/// Users on many company PCs, aren't the helper's own and don't count.
pub(crate) fn admits_memberships(sids: &[String]) -> Result<(), Refusal> {
    if sids
        .iter()
        .any(|sid| sid.starts_with(BUILTIN) && sid != USERS)
    {
        return Err(Refusal::Privileged);
    }
    Ok(())
}

/// The helper's own S4U token, before restriction: Users is enabled, and nothing makes it an
/// administrator, however it got there.
pub(crate) fn admits_groups(groups: &[TokenGroup]) -> Result<(), Refusal> {
    let is_user = groups
        .iter()
        .any(|group| group.sid == USERS && group.attributes & ENABLED != 0);
    let is_administrator = groups
        .iter()
        .any(|group| group.sid == ADMINISTRATORS || group.sid == LOCAL_ADMINISTRATOR);
    if !is_user || is_administrator {
        return Err(Refusal::Privileged);
    }
    Ok(())
}

/// Whether the helper's S4U token is the batch logon it was asked for, carrying the NETWORK
/// group the service added so NETWORK deny ACEs still apply to it, as to a local requester's.
pub(crate) fn has_helper_logon_groups(groups: &[TokenGroup]) -> bool {
    groups.iter().any(|group| group.sid == BATCH) && groups.iter().any(|group| group.sid == NETWORK)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MACHINE: &str = "S-1-5-21-100-200-300";
    const DOMAIN_USER: &str = "S-1-5-21-7-8-9-1105";
    const ENTRA_USER: &str = "S-1-12-1-11-22-33-44";

    #[test]
    fn local_accounts_keep_their_own_logon_and_work_accounts_get_a_helper() {
        assert_eq!(
            requester("S-1-5-21-100-200-300-1001", MACHINE),
            Some(Requester::Local)
        );
        assert_eq!(
            requester("S-1-5-21-100-200-300-500", MACHINE),
            Some(Requester::Local)
        );
        assert_eq!(requester(DOMAIN_USER, MACHINE), Some(Requester::Helper));
        assert_eq!(requester(ENTRA_USER, MACHINE), Some(Requester::Helper));
        assert_eq!(
            requester("S-1-5-21-100-200-3000-1001", MACHINE),
            Some(Requester::Helper)
        );
        for sid in [
            "S-1-5-18",
            "S-1-5-19",
            "S-1-5-80-1-2-3-4-5",
            "S-1-5-21-100-200-300",
        ] {
            assert_eq!(requester(sid, MACHINE), None, "{sid}");
        }
        for machine in [
            "",
            "S-1-5-21-100-200",
            "S-1-5-21-100-200-300-1",
            "S-1-5-21-1-2-x",
        ] {
            assert_eq!(requester(DOMAIN_USER, machine), None, "{machine}");
        }
    }

    #[test]
    fn domain_controllers_never_get_a_helper() {
        assert_eq!(admits_platform(2), Err(Refusal::DomainController));
        for workstation_or_server in [1, 3] {
            assert_eq!(admits_platform(workstation_or_server), Ok(()));
        }
    }

    #[test]
    fn names_are_deterministic_short_and_separate_users() {
        let first = name(DOMAIN_USER);
        assert_eq!(first, name(DOMAIN_USER));
        assert_eq!(first.len(), MAX_NAME);
        assert!(first.starts_with(PREFIX));
        assert!(
            first[PREFIX.len()..]
                .bytes()
                .all(|byte| NAME_ALPHABET.contains(&byte))
        );
        assert_ne!(first, name(ENTRA_USER));
        assert_ne!(first, name("S-1-5-21-7-8-9-1106"));
        assert_eq!(first, "cmlinux-eu42wcfukl5u");
        let mut seen = std::collections::HashSet::new();
        for rid in 1000..6000 {
            assert!(seen.insert(name(&format!("S-1-5-21-7-8-9-{rid}"))));
        }
    }

    fn counter() -> impl FnMut(&mut [u8]) -> io::Result<()> {
        let mut next = 0u8;
        move |bytes: &mut [u8]| {
            for byte in bytes {
                *byte = next;
                next = next.wrapping_add(1);
            }
            Ok(())
        }
    }

    #[test]
    fn passwords_are_long_complex_terminated_and_omit_the_name() {
        let password = password("cmlinux-abc", counter()).unwrap();
        assert_eq!(password.len(), PASSWORD_LENGTH + 1);
        assert_eq!(password.last(), Some(&0));
        let text = String::from_utf16(&password[..PASSWORD_LENGTH]).unwrap();
        assert!(text.chars().any(|c| c.is_ascii_uppercase()));
        assert!(text.chars().any(|c| c.is_ascii_lowercase()));
        assert!(text.chars().any(|c| c.is_ascii_digit()));
        assert!(text.chars().any(|c| c == '-' || c == '_'));
        assert!(text.chars().all(|c| PASSWORD_ALPHABET.contains(&(c as u8))));
    }

    #[test]
    fn weak_or_failing_randomness_never_yields_a_password() {
        assert!(
            password("cmlinux-abc", |bytes: &mut [u8]| {
                bytes.fill(0);
                Ok(())
            })
            .is_err()
        );
        assert!(
            password("cmlinux-abc", |_: &mut [u8]| Err(io::Error::other(
                "no entropy"
            )))
            .is_err()
        );
        // The first draw spells "ABCD…", which contains the name and forces another.
        let mut calls = 0;
        let password = password("abcdefg", |bytes: &mut [u8]| {
            calls += 1;
            let step = if calls == 1 { 1 } else { 7 };
            for (index, byte) in bytes.iter_mut().enumerate() {
                *byte = (index * step) as u8;
            }
            Ok(())
        })
        .unwrap();
        assert_eq!(calls, 2);
        let text = String::from_utf16(&password[..PASSWORD_LENGTH]).unwrap();
        assert!(!text.to_ascii_lowercase().contains("abcdefg"));
    }

    #[test]
    fn repaired_flags_add_the_required_ones_and_clear_only_a_lockout() {
        assert_eq!(repaired_flags(UF_SCRIPT), REQUIRED_FLAGS);
        assert_eq!(repaired_flags(REQUIRED_FLAGS | UF_LOCKOUT), REQUIRED_FLAGS);
        let disabled = 0x0002;
        assert_eq!(repaired_flags(disabled), REQUIRED_FLAGS | disabled);
        for flag in [
            UF_PASSWD_CANT_CHANGE,
            UF_DONT_EXPIRE_PASSWD,
            UF_NOT_DELEGATED,
        ] {
            assert_ne!(REQUIRED_FLAGS & flag, 0);
        }
    }

    fn group(sid: &str, attributes: u32) -> TokenGroup {
        TokenGroup {
            sid: sid.to_owned(),
            attributes,
        }
    }

    fn plain() -> Vec<TokenGroup> {
        vec![
            group("S-1-1-0", ENABLED),
            group(USERS, ENABLED),
            group("S-1-5-11", ENABLED),
            group(BATCH, ENABLED),
            group(NETWORK, ENABLED),
            group("S-1-5-113", ENABLED),
            group("S-1-2-0", ENABLED),
        ]
    }

    #[test]
    fn only_users_is_allowed_among_the_helpers_own_builtin_groups() {
        let sids = |list: &[&str]| list.iter().map(|sid| (*sid).to_owned()).collect::<Vec<_>>();
        assert_eq!(admits_memberships(&sids(&[USERS])), Ok(()));
        assert_eq!(admits_memberships(&[]), Ok(()));
        assert_eq!(
            admits_memberships(&sids(&[USERS, "S-1-5-21-100-200-300-1010"])),
            Ok(())
        );
        for other in [
            "S-1-5-32-544",
            "S-1-5-32-546",
            "S-1-5-32-551",
            "S-1-5-32-555",
            "S-1-5-32-562",
            "S-1-5-32-578",
            "S-1-5-32-583",
            "S-1-5-32-9999",
        ] {
            assert_eq!(
                admits_memberships(&sids(&[USERS, other])),
                Err(Refusal::Privileged),
                "{other}"
            );
        }
    }

    #[test]
    fn a_token_reaching_builtin_groups_through_everyone_is_still_admitted() {
        assert_eq!(admits_groups(&plain()), Ok(()));
        // Authenticated Users in Remote Desktop Users or Distributed COM Users, and the like.
        for nested in [
            "S-1-5-32-555",
            "S-1-5-32-562",
            "S-1-5-32-559",
            "S-1-5-32-583",
        ] {
            let mut groups = plain();
            groups.push(group(nested, ENABLED));
            assert_eq!(admits_groups(&groups), Ok(()), "{nested}");
        }
        for administrator in [ADMINISTRATORS, LOCAL_ADMINISTRATOR] {
            for attributes in [ENABLED, 0x10] {
                let mut groups = plain();
                groups.push(group(administrator, attributes));
                assert_eq!(
                    admits_groups(&groups),
                    Err(Refusal::Privileged),
                    "{administrator}"
                );
            }
        }
        let without_users: Vec<_> = plain().into_iter().filter(|g| g.sid != USERS).collect();
        assert_eq!(admits_groups(&without_users), Err(Refusal::Privileged));
        let mut disabled_users = plain();
        disabled_users[1].attributes = 0x10;
        assert_eq!(admits_groups(&disabled_users), Err(Refusal::Privileged));
        assert_eq!(admits_privilege(USER_PRIV_USER), Ok(()));
        assert_eq!(admits_privilege(0), Err(Refusal::Privileged));
        assert_eq!(admits_privilege(2), Err(Refusal::Privileged));
    }

    #[test]
    fn a_helper_token_is_the_batch_logon_asked_for_with_network_added() {
        assert!(has_helper_logon_groups(&plain()));
        for missing in [BATCH, NETWORK] {
            let mut groups = plain();
            groups.retain(|g| g.sid != missing);
            assert!(!has_helper_logon_groups(&groups), "{missing}");
        }
        assert_eq!(SIGN_IN_RIGHTS[0], "SeBatchLogonRight");
        for denied in ["SeDenyNetworkLogonRight", "SeDenyServiceLogonRight"] {
            assert!(SIGN_IN_RIGHTS.contains(&denied));
        }
    }
}
