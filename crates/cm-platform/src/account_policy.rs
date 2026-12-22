use std::path::PathBuf;
use std::sync::RwLock;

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

/// Folders outside the data folder that hold accounts' Linux disks, in `<folder>\<account id>`.
static DISK_LOCATIONS: RwLock<Vec<PathBuf>> = RwLock::new(Vec::new());

/// The list is the whole process's, so tests that name locations take turns, each from an empty
/// list.
#[cfg(test)]
pub(crate) fn naming_locations() -> std::sync::MutexGuard<'static, ()> {
    static TURN: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let turn = TURN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    set_disk_locations(Vec::new());
    turn
}

/// Names every folder outside the data folder that holds accounts' Linux disks, in place of those
/// named before. On Windows the checks of owned files then let an account's own Linux write to
/// its files there, as in the data folder; in a folder not named here they refuse such a file.
pub fn set_disk_locations(folders: Vec<PathBuf>) {
    *DISK_LOCATIONS
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = folders;
}

/// The account whose Linux may use the file at `path`, given the data folder.
#[cfg(any(windows, test))]
pub(crate) fn guest_of(data: &str, path: &str) -> Option<(Uuid, AccountGuestKind)> {
    // Naming a folder in the data folder lets nobody into more of it.
    if parts_below(data, path).is_some() {
        return guest_path(data, path);
    }
    DISK_LOCATIONS
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .find_map(|folder| location_path(folder.to_str()?, path))
}

/// The parts of `path` below `root`, in lower case; nothing for a path that isn't plainly there.
#[cfg(any(windows, test))]
fn parts_below(root: &str, path: &str) -> Option<Vec<String>> {
    let normalize = |value: &str| {
        value
            .trim_start_matches(r"\\?\")
            .replace('/', "\\")
            .to_ascii_lowercase()
    };
    let root = normalize(root);
    let path = normalize(path);
    let relative = path.strip_prefix(&(root.trim_end_matches('\\').to_owned() + "\\"))?;
    let parts: Vec<_> = relative.split('\\').map(str::to_owned).collect();
    parts
        .iter()
        .all(|part| !part.is_empty() && !matches!(part.as_str(), "." | ".."))
        .then_some(parts)
}

#[cfg(any(windows, test))]
fn account_folder(name: &str) -> Option<Uuid> {
    let account = Uuid::parse_str(name).ok().filter(|id| !id.is_nil())?;
    (account.to_string() == name).then_some(account)
}

#[cfg(any(windows, test))]
fn guest_path(data: &str, path: &str) -> Option<(Uuid, AccountGuestKind)> {
    let parts = parts_below(data, path)?;
    let [instances, account, folder, ..] = parts.as_slice() else {
        return None;
    };
    if instances != "instances" || folder != "vm" {
        return None;
    }
    Some((account_folder(account)?, AccountGuestKind::Linux))
}

#[cfg(any(windows, test))]
fn location_path(location: &str, path: &str) -> Option<(Uuid, AccountGuestKind)> {
    let parts = parts_below(location, path)?;
    Some((account_folder(parts.first()?)?, AccountGuestKind::Linux))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for path in [root.to_owned(), format!("{root}\\instances"), base] {
            assert_eq!(guest_path(root, &path), None);
        }
    }

    #[test]
    fn a_named_location_admits_an_accounts_own_folder_only() {
        let id = Uuid::from_u128(1);
        let linux = Some((id, AccountGuestKind::Linux));
        for location in [
            r"D:\Claude Manager Linux",
            r"D:\Claude Manager Linux\",
            r"\\?\D:\Claude Manager Linux",
            "d:/claude manager linux",
        ] {
            for path in [
                format!(r"\\?\D:\Claude Manager Linux\{id}\disk.img"),
                format!(r"D:\Claude Manager Linux\{id}"),
            ] {
                assert_eq!(location_path(location, &path), linux, "{location} {path}");
            }
        }
        let location = r"D:\Claude Manager Linux";
        for path in [
            location.to_owned(),
            format!(r"{location}\location.json"),
            format!(r"{location}\.moving-{id}\disk.img"),
            format!(r"{location}\.trash\{id}\disk.img"),
            format!(r"{location}\{id}.old\disk.img"),
            format!(r"{location}\{}\disk.img", id.simple()),
            format!(r"{location}\{}\disk.img", Uuid::nil()),
            format!(r"{location}\{id}\..\disk.img"),
            format!(r"{location}\.\{id}\disk.img"),
            format!(r"{location} (dev)\{id}\disk.img"),
            format!(r"E:\Claude Manager Linux\{id}\disk.img"),
            format!(r"D:\Other\Claude Manager Linux\{id}\disk.img"),
            format!(r"C:\Users\a\{id}\disk.img"),
        ] {
            assert_eq!(location_path(location, &path), None, "{path}");
        }
    }

    #[test]
    fn only_locations_named_last_count_and_the_data_folder_always_does() {
        let data = r"C:\Users\a\AppData\Local\dev.zoe.claude-manager";
        let id = Uuid::from_u128(1);
        let linux = Some((id, AccountGuestKind::Linux));
        let own = format!(r"{data}\instances\{id}\vm\disk.img");
        let first = format!(r"D:\Claude Manager Linux\{id}\disk.img");
        let second = format!(r"E:\VMs\Claude Manager Linux\{id}\disk.img");
        let _turn = naming_locations();
        let found = || [&own, &first, &second].map(|path| guest_of(data, path));
        assert_eq!(found(), [linux, None, None]);
        set_disk_locations(vec![
            r"D:\Claude Manager Linux".into(),
            r"E:\VMs\Claude Manager Linux".into(),
        ]);
        assert_eq!(found(), [linux, linux, linux]);
        set_disk_locations(vec![r"E:\VMs\Claude Manager Linux".into()]);
        assert_eq!(found(), [linux, None, linux]);
        set_disk_locations(vec![format!(r"{data}\instances").into()]);
        assert_eq!(found(), [linux, None, None]);
        let keys = format!(r"{data}\instances\{id}\keys\secret");
        assert_eq!(guest_of(data, &keys), None);
        set_disk_locations(Vec::new());
        assert_eq!(found(), [linux, None, None]);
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
