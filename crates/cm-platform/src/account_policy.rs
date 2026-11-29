use sha2::{Digest, Sha256};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccountGuestKind {
    Linux,
}

pub fn windows_linux_account_sid(user_sid: &str, account: Uuid) -> String {
    linux_sid(&format!("ClaudeManager.Linux.Account:{user_sid}:{account}"))
}

pub fn windows_linux_assets_sid() -> String {
    linux_sid("ClaudeManager.Linux.Assets:v1")
}

fn linux_sid(purpose: &str) -> String {
    let digest = Sha256::digest(purpose.as_bytes());
    let mut sid = "S-1-5-21".to_owned();
    for word in digest[..16].as_chunks::<4>().0 {
        let word = u32::from_le_bytes(*word);
        sid.push_str(&format!("-{word}"));
    }
    sid
}

#[cfg(any(windows, test))]
pub(crate) fn allowed_file_ace(
    sid: &str,
    mask: u32,
    owner: &str,
    guests: &[String],
    private: bool,
) -> bool {
    sid == owner
        || sid == "S-1-5-18"
        || sid == "S-1-5-32-544"
        || (!private && (mask & !0xa012_00a9 == 0 || guests.iter().any(|guest| guest == sid)))
}

/// Chromium's capability SID for `lpacChromeNetworkSandbox`, which it grants write access to
/// the profile's network and cache folders.
#[cfg(any(windows, test))]
const BROWSER_NETWORK_SANDBOX_SID: &str = "S-1-15-3-1024-1528657515-1944437972-2795272136-1227674495-293963776-353393192-4060142787-1908764039";

/// That capability may change content, never ownership, permissions or everything at once.
#[cfg(any(windows, test))]
pub(crate) fn allowed_browser_profile_ace(sid: &str, mask: u32) -> bool {
    const WRITE_DAC: u32 = 0x0004_0000;
    const WRITE_OWNER: u32 = 0x0008_0000;
    const GENERIC_ALL: u32 = 0x1000_0000;
    sid == BROWSER_NETWORK_SANDBOX_SID && mask & (WRITE_DAC | WRITE_OWNER | GENERIC_ALL) == 0
}

pub fn account_guest_name(user_sid: &str, account: Uuid, kind: AccountGuestKind) -> String {
    let domain = match kind {
        AccountGuestKind::Linux => "linux",
    };
    let digest = Sha256::digest(format!("{user_sid}:{domain}:{account}").as_bytes());
    // AppContainer names are limited to 64 characters; base32 retains all 256 hash bits.
    let mut suffix = String::with_capacity(52);
    let mut buffer = 0u32;
    let mut bits = 0u8;
    const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";
    for byte in digest {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            suffix.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits != 0 {
        suffix.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    format!("CM.Guest.{suffix}")
}

#[cfg(any(windows, test))]
pub(crate) fn guest_path(root: &str, path: &str) -> Option<(Uuid, AccountGuestKind)> {
    let normalize = |value: &str| {
        value
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    let root = normalize(root);
    let path = normalize(path);
    let relative = path.strip_prefix(&(root.trim_end_matches('\\').to_owned() + "\\"))?;
    let parts: Vec<_> = relative.split('\\').collect();
    if parts.len() < 3
        || parts[0] != "instances"
        || parts
            .iter()
            .any(|p| p.is_empty() || matches!(*p, "." | ".."))
    {
        return None;
    }
    let account = Uuid::parse_str(parts[1]).ok().filter(|id| !id.is_nil())?;
    if account.to_string() != parts[1] {
        return None;
    }
    let kind = match parts[2] {
        "vm" => AccountGuestKind::Linux,
        _ => return None,
    };
    Some((account, kind))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_profiles_accept_only_chromiums_network_sandbox() {
        for mask in [0x0013_01bf, 0xe001_0000] {
            assert!(allowed_browser_profile_ace(
                BROWSER_NETWORK_SANDBOX_SID,
                mask
            ));
        }
        for mask in [0x0004_0000, 0x0008_0000, 0x1000_0000] {
            assert!(!allowed_browser_profile_ace(
                BROWSER_NETWORK_SANDBOX_SID,
                mask
            ));
        }
        assert!(!allowed_browser_profile_ace("S-1-15-3-1024-1", 0x0013_01bf));
        assert!(!allowed_browser_profile_ace("S-1-1-0", 0x0013_01bf));
    }
    #[test]
    fn linux_principals_are_stable_and_scoped_to_user_and_account() {
        let account = Uuid::from_u128(1);
        let first = windows_linux_account_sid("S-1-5-21-1", account);
        assert_eq!(first, windows_linux_account_sid("S-1-5-21-1", account));
        assert_ne!(first, windows_linux_account_sid("S-1-5-21-2", account));
        assert_ne!(
            first,
            windows_linux_account_sid("S-1-5-21-1", Uuid::from_u128(2))
        );
        assert_ne!(first, windows_linux_assets_sid());
        assert!(first.starts_with("S-1-5-21-"));
        assert_eq!(first.split('-').count(), 8);
    }

    #[test]
    fn linux_principals_keep_their_values_and_admit_only_their_own_account() {
        let account = Uuid::from_u128(1);
        let user = "S-1-5-21-1-2-3-1001";
        let linux = windows_linux_account_sid(user, account);
        assert_eq!(linux, "S-1-5-21-1064468230-190245941-1222831367-2511517261");
        assert_eq!(
            windows_linux_assets_sid(),
            "S-1-5-21-1000669800-670510069-1248252867-579514687"
        );
        let grants = vec![linux.clone()];
        assert!(allowed_file_ace(&linux, 2, user, &grants, false));
        assert!(!allowed_file_ace(&linux, 2, user, &grants, true));
        assert!(!allowed_file_ace(
            &windows_linux_account_sid(user, Uuid::from_u128(2)),
            2,
            user,
            &grants,
            false,
        ));
    }

    #[test]
    fn guest_aces_never_apply_to_private_files_or_other_accounts() {
        let guests = vec!["legacy-container".to_owned(), "linux-account".to_owned()];
        for guest in &guests {
            assert!(allowed_file_ace(guest, 2, "owner", &guests, false));
            assert!(!allowed_file_ace(guest, 2, "owner", &guests, true));
        }
        assert!(!allowed_file_ace(
            "other-account",
            2,
            "owner",
            &guests,
            false
        ));
        assert!(allowed_file_ace("reader", 0x0012_0089, "owner", &[], false));
        assert!(!allowed_file_ace("reader", 0x0012_0089, "owner", &[], true));
    }
    #[test]
    fn only_exact_account_guest_subtrees_admit_the_corresponding_container() {
        let root = r"C:\Users\a\AppData\Local\dev.zoe.claude-manager";
        let id = Uuid::from_u128(1);
        let base = format!("{root}\\instances\\{id}");
        assert_eq!(
            guest_path(root, &format!("{base}\\vm\\disk.img")),
            Some((id, AccountGuestKind::Linux))
        );
        for suffix in [
            "keys\\secret",
            "other\\data",
            "vm-other\\a",
            "vm\\..\\keys",
            "vm\\.\\disk",
        ] {
            assert_eq!(guest_path(root, &format!("{base}\\{suffix}")), None);
        }
        assert_eq!(
            guest_path(root, &format!("{root}-other\\instances\\{id}\\vm")),
            None
        );
        assert_eq!(
            guest_path(root, &format!("{root}\\instances\\not-uuid\\vm")),
            None
        );
    }
    #[test]
    fn account_names_separate_users_and_accounts() {
        let name = account_guest_name("S-1-5-21-1", Uuid::from_u128(1), AccountGuestKind::Linux);
        assert_eq!(
            name,
            "CM.Guest.7g2eedjkyqdgxxdva7sb4wjshhjb444axhzwwhhxgd6d5dqxgsta"
        );
        assert_eq!(name.len(), 61);
        assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.'));
        assert_ne!(
            name,
            account_guest_name("S-1-5-21-2", Uuid::from_u128(1), AccountGuestKind::Linux)
        );
        assert_ne!(
            name,
            account_guest_name("S-1-5-21-1", Uuid::from_u128(2), AccountGuestKind::Linux)
        );
    }
}
