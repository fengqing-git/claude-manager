//! What is done about a folder that is there already when a private one is asked for. Windows
//! passes a folder's access list on to everything below it each time the list is set, so a folder
//! with thousands of files is written only when it is not private already.

use std::io;

/// BUILTIN\Administrators.
pub(crate) const ADMINISTRATORS: &str = "S-1-5-32-544";

// SECURITY_DESCRIPTOR_CONTROL.
const DACL_PRESENT: u16 = 0x0004;
const DACL_PROTECTED: u16 = 0x1000;
const SELF_RELATIVE: u16 = 0x8000;

// ACCESS_ALLOWED_ACE_TYPE and ACCESS_DENIED_ACE_TYPE, the two kinds laid out alike.
const ALLOWED: u8 = 0;
const DENIED: u8 = 1;
/// OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE.
const PASSED_ON: u8 = 0x03;
/// And INHERIT_ONLY_ACE.
const ONLY_PASSED_ON: u8 = 0x0b;
/// FILE_ALL_ACCESS.
const FULL_CONTROL: u32 = 0x001f_01ff;
/// GENERIC_ALL, which becomes FILE_ALL_ACCESS in what is made inside.
const EVERYTHING: u32 = 0x1000_0000;

/// One entry of an access list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) kind: u8,
    pub(crate) flags: u8,
    pub(crate) rights: u32,
    pub(crate) sid: String,
}

/// Whose a folder is and who can use it, as its security descriptor says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Protection {
    pub(crate) owner: String,
    /// Nothing comes from the folder above.
    pub(crate) is_protected: bool,
    pub(crate) entries: Vec<Entry>,
}

/// An open folder.
pub(crate) trait Folder {
    fn owner(&self) -> io::Result<String>;
    /// `None` unless all of it is certain.
    fn protection(&self) -> Option<Protection>;
    /// Gives it back to the person from the Administrators group.
    fn take_back(&self) -> io::Result<()>;
    /// Sets the access list that lets only the person in.
    fn protect(&self) -> io::Result<()>;
}

/// Makes a folder that is there already private to `me`; one that is private stays untouched.
pub(crate) fn make_private(folder: &impl Folder, me: &str) -> io::Result<()> {
    if is_to_take_back(&folder.owner()?, me)? {
        folder.take_back()?;
    }
    if folder
        .protection()
        .is_some_and(|found| found.is_private_to(me))
    {
        return Ok(());
    }
    folder.protect()
}

/// Accepts a folder that is there already as it is, whoever else can use it.
pub(crate) fn accept(folder: &impl Folder, me: &str) -> io::Result<()> {
    is_to_take_back(&folder.owner()?, me)?;
    Ok(())
}

/// Whether what `owner` has is `me`'s after all: an elevated run leaves its files to the
/// Administrators group. Anybody else's is refused.
pub(crate) fn is_to_take_back(owner: &str, me: &str) -> io::Result<bool> {
    if owner == me {
        return Ok(false);
    }
    if owner == ADMINISTRATORS {
        return Ok(true);
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "directory belongs to another user",
    ))
}

impl Protection {
    /// Reads a self-relative security descriptor. `None` when it has no access list, which lets
    /// everybody in, or when anything in it does not add up.
    pub(crate) fn read(descriptor: &[u8]) -> Option<Self> {
        let control = u16_at(descriptor, 2)?;
        if descriptor.first() != Some(&1)
            || control & SELF_RELATIVE == 0
            || control & DACL_PRESENT == 0
        {
            return None;
        }
        let (owner, _) = read_sid(part(descriptor, 4)?)?;
        let list = part(descriptor, 16)?;
        let length = usize::from(u16_at(list, 2)?);
        let mut rest = list.get(8..length)?;
        let mut entries = Vec::new();
        for _ in 0..u16_at(list, 4)? {
            let (entry, after) = rest.split_at_checked(usize::from(u16_at(rest, 2)?))?;
            entries.push(Entry::read(entry)?);
            rest = after;
        }
        Some(Self {
            owner,
            is_protected: control & DACL_PROTECTED != 0,
            entries,
        })
    }

    /// Exactly what a private folder of ours has: `me` owns it, and `me` alone may do everything,
    /// there and in all that is made inside. That is one entry, or the two Windows made of the
    /// one with generic rights that versions up to 0.1.66 set.
    pub(crate) fn is_private_to(&self, me: &str) -> bool {
        let lets_me = |entry: &Entry, flags: u8, rights: &[u32]| {
            entry.kind == ALLOWED
                && entry.flags == flags
                && rights.contains(&entry.rights)
                && entry.sid == me
        };
        let is_mine_alone = match self.entries.as_slice() {
            [all] => lets_me(all, PASSED_ON, &[FULL_CONTROL]),
            [here, inside] => {
                lets_me(here, 0, &[FULL_CONTROL])
                    && lets_me(inside, ONLY_PASSED_ON, &[EVERYTHING, FULL_CONTROL])
            }
            _ => false,
        };
        self.owner == me && self.is_protected && is_mine_alone
    }
}

impl Entry {
    /// `None` for the kinds that hold more than rights and one SID, and unless those two take up
    /// all of the entry.
    fn read(bytes: &[u8]) -> Option<Self> {
        let kind = *bytes.first()?;
        let (sid, length) = read_sid(bytes.get(8..)?)?;
        if kind > DENIED || bytes.len() != 8 + length {
            return None;
        }
        Some(Self {
            kind,
            flags: *bytes.get(1)?,
            rights: u32_at(bytes, 4)?,
            sid,
        })
    }
}

/// The SID at the start of `bytes`, written as Windows writes it, and how long it is there.
fn read_sid(bytes: &[u8]) -> Option<(String, usize)> {
    let ([1, count, 0, 0, authority @ ..], _) = bytes.split_first_chunk::<8>()? else {
        return None;
    };
    let length = 8 + 4 * usize::from(*count);
    let mut sid = format!("S-1-{}", u32::from_be_bytes(*authority));
    for number in bytes.get(8..length)?.as_chunks::<4>().0 {
        sid.push_str(&format!("-{}", u32::from_le_bytes(*number)));
    }
    Some((sid, length))
}

/// What the offset kept at `at` leads to; offset 0 says there is nothing.
fn part(descriptor: &[u8], at: usize) -> Option<&[u8]> {
    match usize::try_from(u32_at(descriptor, at)?).ok()? {
        0 => None,
        offset => descriptor.get(offset..),
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk::<2>()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(at..)?.first_chunk::<4>()?))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const ME: &str = "S-1-5-21-1-2-3-1001";
    const SOMEBODY: &str = "S-1-5-21-1-2-3-1002";
    const EVERYONE: &str = "S-1-1-0";

    fn entry() -> Entry {
        Entry {
            kind: 0,
            flags: 0x03,
            rights: 0x001f_01ff,
            sid: ME.to_owned(),
        }
    }

    fn private() -> Protection {
        Protection {
            owner: ME.to_owned(),
            is_protected: true,
            entries: vec![entry()],
        }
    }

    /// As Windows keeps the one entry when it is set with generic rights.
    fn private_of_an_earlier_version(rights: u32) -> Protection {
        Protection {
            entries: vec![
                Entry {
                    flags: 0,
                    ..entry()
                },
                Entry {
                    flags: 0x0b,
                    rights,
                    ..entry()
                },
            ],
            ..private()
        }
    }

    fn but(change: fn(&mut Protection)) -> Option<Protection> {
        let mut found = private();
        change(&mut found);
        Some(found)
    }

    fn earlier_but(change: fn(&mut Protection)) -> Option<Protection> {
        let mut found = private_of_an_earlier_version(0x1000_0000);
        change(&mut found);
        Some(found)
    }

    /// Everything that makes a folder not certainly private, one at a time.
    fn doubts() -> Vec<(&'static str, Option<Protection>)> {
        vec![
            ("it could not be read", None),
            (
                "somebody else owns it",
                but(|found| found.owner = SOMEBODY.to_owned()),
            ),
            (
                "it takes entries from above",
                but(|found| found.is_protected = false),
            ),
            ("nobody is let in", but(|found| found.entries.clear())),
            (
                "another person is let in too",
                but(|found| {
                    found.entries.push(Entry {
                        sid: EVERYONE.to_owned(),
                        ..entry()
                    });
                }),
            ),
            (
                "the entry is there twice",
                but(|found| found.entries.push(entry())),
            ),
            (
                "the entry is another person's",
                but(|found| found.entries[0].sid = SOMEBODY.to_owned()),
            ),
            (
                "the entry keeps the person out",
                but(|found| found.entries[0].kind = 1),
            ),
            (
                "files made inside do not get it",
                but(|found| found.entries[0].flags = 0x02),
            ),
            (
                "folders made inside do not get it",
                but(|found| found.entries[0].flags = 0x01),
            ),
            (
                "nothing made inside gets it",
                but(|found| found.entries[0].flags = 0),
            ),
            (
                "it stops one level down",
                but(|found| found.entries[0].flags = 0x07),
            ),
            (
                "it is only for what is inside",
                but(|found| found.entries[0].flags = 0x0b),
            ),
            (
                "it came from above",
                but(|found| found.entries[0].flags = 0x13),
            ),
            (
                "it lets the person do less",
                but(|found| found.entries[0].rights = 0x0013_01bf),
            ),
            (
                "its rights are still the generic ones",
                but(|found| found.entries[0].rights = 0x1000_0000),
            ),
            (
                "what is made inside is another person's",
                earlier_but(|found| found.entries[1].sid = SOMEBODY.to_owned()),
            ),
            (
                "the folder itself is another person's",
                earlier_but(|found| found.entries[0].sid = SOMEBODY.to_owned()),
            ),
            (
                "it lets the person do less inside",
                earlier_but(|found| found.entries[1].rights = 0x8000_0000),
            ),
            (
                "files made inside do not get the second entry",
                earlier_but(|found| found.entries[1].flags = 0x0a),
            ),
            (
                "its two entries are the other way round",
                earlier_but(|found| found.entries.reverse()),
            ),
            (
                "another person comes after the two",
                earlier_but(|found| {
                    found.entries.push(Entry {
                        sid: EVERYONE.to_owned(),
                        ..entry()
                    });
                }),
            ),
        ]
    }

    /// Counts what is done to it.
    struct Fake {
        owner: Option<&'static str>,
        protection: Option<Protection>,
        taken_back: Cell<u32>,
        written: Cell<u32>,
    }

    impl Fake {
        fn new(owner: &'static str, protection: Option<Protection>) -> Self {
            Self {
                owner: Some(owner),
                protection,
                taken_back: Cell::new(0),
                written: Cell::new(0),
            }
        }

        fn done(&self) -> (u32, u32) {
            (self.taken_back.get(), self.written.get())
        }
    }

    impl Folder for Fake {
        fn owner(&self) -> io::Result<String> {
            self.owner
                .map(str::to_owned)
                .ok_or_else(|| io::Error::other("no owner"))
        }

        fn protection(&self) -> Option<Protection> {
            self.protection.clone()
        }

        fn take_back(&self) -> io::Result<()> {
            self.taken_back.set(self.taken_back.get() + 1);
            Ok(())
        }

        fn protect(&self) -> io::Result<()> {
            self.written.set(self.written.get() + 1);
            Ok(())
        }
    }

    /// Every way a private folder of ours is stored.
    fn private_ones() -> [Protection; 3] {
        [
            private(),
            private_of_an_earlier_version(0x1000_0000),
            private_of_an_earlier_version(0x001f_01ff),
        ]
    }

    #[test]
    fn only_exactly_our_own_lists_count_as_private() {
        for found in private_ones() {
            assert!(found.is_private_to(ME));
            assert!(!found.is_private_to(SOMEBODY));
        }
        for (doubt, found) in doubts() {
            assert!(
                !found.is_some_and(|found| found.is_private_to(ME)),
                "{doubt}"
            );
        }
    }

    #[test]
    fn a_folder_that_is_private_already_is_not_written() {
        for found in private_ones() {
            let folder = Fake::new(ME, Some(found));
            make_private(&folder, ME).unwrap();
            assert_eq!(folder.done(), (0, 0));
        }
    }

    #[test]
    fn any_doubt_writes_the_folder_once() {
        for (doubt, found) in doubts() {
            let folder = Fake::new(ME, found);
            make_private(&folder, ME).unwrap();
            assert_eq!(folder.done(), (0, 1), "{doubt}");
        }
    }

    #[test]
    fn a_folder_an_elevated_run_left_is_taken_back() {
        let folder = Fake::new(ADMINISTRATORS, None);
        make_private(&folder, ME).unwrap();
        assert_eq!(folder.done(), (1, 1));
        let folder = Fake::new(ADMINISTRATORS, Some(private()));
        make_private(&folder, ME).unwrap();
        assert_eq!(folder.done(), (1, 0), "nothing but its owner was wrong");
    }

    #[test]
    fn another_persons_folder_is_refused_and_left_alone() {
        for protection in [None, Some(private())] {
            let folder = Fake::new(SOMEBODY, protection);
            for refused in [make_private(&folder, ME), accept(&folder, ME)] {
                assert_eq!(refused.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
            }
            assert_eq!(folder.done(), (0, 0));
        }
    }

    #[test]
    fn a_folder_nobody_is_known_to_own_is_left_alone() {
        let folder = Fake {
            owner: None,
            ..Fake::new(ME, None)
        };
        assert!(make_private(&folder, ME).is_err());
        assert!(accept(&folder, ME).is_err());
        assert_eq!(folder.done(), (0, 0));
    }

    #[test]
    fn a_folder_accepted_as_it_is_never_changes() {
        for (doubt, found) in doubts() {
            for owner in [ME, ADMINISTRATORS] {
                let folder = Fake::new(owner, found.clone());
                accept(&folder, ME).unwrap();
                assert_eq!(folder.done(), (0, 0), "{doubt}");
            }
        }
    }

    fn sid(authority: u8, numbers: &[u32]) -> Vec<u8> {
        let mut bytes = vec![1, numbers.len() as u8, 0, 0, 0, 0, 0, authority];
        for number in numbers {
            bytes.extend(number.to_le_bytes());
        }
        bytes
    }

    fn ace(kind: u8, flags: u8, rights: u32, sid: &[u8]) -> Vec<u8> {
        let mut bytes = vec![kind, flags];
        bytes.extend((8 + sid.len() as u16).to_le_bytes());
        bytes.extend(rights.to_le_bytes());
        bytes.extend(sid);
        bytes
    }

    /// A self-relative descriptor: the header, the owner, then the access list.
    fn descriptor(owner: &[u8], entries: &[Vec<u8>]) -> Vec<u8> {
        let list = entries.concat();
        let mut bytes = vec![1, 0];
        bytes.extend((SELF_RELATIVE | DACL_PROTECTED | DACL_PRESENT).to_le_bytes());
        for offset in [20, 0, 0, 20 + owner.len() as u32] {
            bytes.extend(offset.to_le_bytes());
        }
        bytes.extend(owner);
        bytes.extend([2, 0]);
        bytes.extend((8 + list.len() as u16).to_le_bytes());
        bytes.extend((entries.len() as u16).to_le_bytes());
        bytes.extend([0, 0]);
        bytes.extend(list);
        bytes
    }

    fn my_sid() -> Vec<u8> {
        sid(5, &[21, 1, 2, 3, 1001])
    }

    fn my_ace() -> Vec<u8> {
        ace(0, 0x03, 0x001f_01ff, &my_sid())
    }

    #[test]
    fn a_descriptor_reads_as_what_it_says() {
        let found = Protection::read(&descriptor(&my_sid(), &[my_ace()])).unwrap();
        assert_eq!(found, private());

        let mut open = descriptor(
            &sid(5, &[32, 544]),
            &[
                ace(1, 0, 0x0000_0002, &sid(1, &[0])),
                ace(0, 0x10, 0x0012_0089, &sid(5, &[18])),
            ],
        );
        open[3] = 0x80;
        assert_eq!(
            Protection::read(&open).unwrap(),
            Protection {
                owner: ADMINISTRATORS.to_owned(),
                is_protected: false,
                entries: vec![
                    Entry {
                        kind: 1,
                        flags: 0,
                        rights: 0x0000_0002,
                        sid: EVERYONE.to_owned(),
                    },
                    Entry {
                        kind: 0,
                        flags: 0x10,
                        rights: 0x0012_0089,
                        sid: "S-1-5-18".to_owned(),
                    },
                ],
            }
        );
    }

    #[test]
    fn room_left_in_the_access_list_means_nothing() {
        let mut bytes = descriptor(&my_sid(), &[my_ace()]);
        let list = 20 + my_sid().len();
        bytes[list + 2] += 8;
        bytes.extend([0xff; 8]);
        assert_eq!(Protection::read(&bytes), Some(private()));
    }

    #[test]
    fn a_descriptor_that_does_not_add_up_says_nothing() {
        let whole = descriptor(&my_sid(), &[my_ace()]);
        for length in 0..whole.len() {
            assert_eq!(Protection::read(&whole[..length]), None, "cut to {length}");
        }
        let list = 20 + my_sid().len();
        let first = list + 8;
        for (change, at, value) in [
            ("another revision", 0, 2),
            ("no access list present", 2, 0),
            ("not self-relative", 3, 0x10),
            ("no owner", 4, 0),
            ("no access list", 16, 0),
            ("an offset past the end", 17, 0xff),
            ("an owner of another revision", 20, 2),
            ("an owner with too many numbers", 21, 0xff),
            ("a list shorter than its header", list + 2, 4),
            ("a list longer than what is there", list + 3, 0xff),
            ("more entries than there are", list + 4, 2),
            ("an entry of another layout", first, 5),
            ("an entry of no size", first + 2, 0),
            ("an entry larger than the list", first + 3, 0xff),
            ("an entry smaller than its SID", first + 2, 32),
            ("a SID smaller than its entry", first + 9, 4),
        ] {
            let mut bytes = whole.clone();
            bytes[at] = value;
            assert_eq!(Protection::read(&bytes), None, "{change}");
        }
    }
}
