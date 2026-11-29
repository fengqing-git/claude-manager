//! Which helper belongs to which requester, in a registry key only SYSTEM can change, below
//! the runtime's own settings key.

use std::io;

use windows_sys::Win32::Storage::FileSystem::READ_CONTROL;
use windows_sys::Win32::System::Registry::{
    HKEY, KEY_CREATE_SUB_KEY, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};

use crate::helper_account_policy::{
    KeyAce, RECORD_SDDL, RecordValue, is_protected_key, is_trusted_parent_key, parse_record,
    pending_value,
};
use crate::s4u_policy::is_user_sid;
use crate::windows::permissions::Descriptor;
use crate::windows::registry::{Key, MACHINE, delete_key};

const PARENT: &str = r"SOFTWARE\ClaudeManager";
const NAME: &str = "LinuxHelpers";
const PATH: &str = r"SOFTWARE\ClaudeManager\LinuxHelpers";
/// Longest value read back: a SID's text, or a pending nonce.
const MAX_VALUE: usize = 184;

pub(super) struct Record(Key);

impl Record {
    /// The record for reading and writing, created protected the first time. Both keys must
    /// be real keys, not links. The record key is owned by SYSTEM and changeable by nobody
    /// else; its parent, which the runtime's other settings share, may also be changed by
    /// administrators. A key is opened without following links first and created only when
    /// it is missing, so creating never follows a link either.
    pub(super) fn open() -> io::Result<Self> {
        let descriptor = Descriptor::parse(RECORD_SDDL)?;
        let parent = opened_or_created(
            MACHINE,
            PARENT,
            KEY_CREATE_SUB_KEY | READ_CONTROL,
            &descriptor,
            is_trusted_parent_key,
        )?;
        let key = opened_or_created(
            parent.raw(),
            NAME,
            KEY_SET_VALUE | READ_CONTROL,
            &descriptor,
            is_protected_key,
        )?;
        Ok(Self(key))
    }

    /// The record as it is, for an administrator removing it; `None` when there is none.
    pub(super) fn existing() -> io::Result<Option<Self>> {
        let Some(parent) = trusted(MACHINE, PARENT, READ_CONTROL, is_trusted_parent_key)? else {
            return Ok(None);
        };
        Ok(trusted(parent.raw(), NAME, READ_CONTROL, is_protected_key)?.map(Self))
    }

    /// What is recorded for `requester`. A value this service doesn't write fails closed.
    pub(super) fn helper(&self, requester: &str, machine: &str) -> io::Result<Option<RecordValue>> {
        if !is_user_sid(requester) {
            return Err(denied("invalid helper account requester"));
        }
        match self.0.string(requester, MAX_VALUE)? {
            None => Ok(None),
            Some(value) => parse_record(&value, machine)
                .map(Some)
                .ok_or_else(|| denied("the helper account record is invalid")),
        }
    }

    pub(super) fn set(&self, requester: &str, helper: &str) -> io::Result<()> {
        self.write(requester, helper)
    }

    /// Notes that creating the helper begins with `nonce`, before the account exists.
    pub(super) fn set_pending(&self, requester: &str, nonce: &str) -> io::Result<()> {
        self.write(requester, &pending_value(nonce))
    }

    fn write(&self, requester: &str, value: &str) -> io::Result<()> {
        if !is_user_sid(requester) {
            return Err(denied("invalid helper account requester"));
        }
        self.0.set_string(requester, value, REG_SZ)
    }

    pub(super) fn remove(&self, requester: &str) -> io::Result<()> {
        self.0.delete_value(requester)
    }

    /// Every requester with a record; other values are left alone.
    pub(super) fn requesters(&self) -> io::Result<Vec<String>> {
        Ok(self
            .0
            .value_names()?
            .into_iter()
            .filter(|name| is_user_sid(name))
            .collect())
    }

    /// Deletes the record, and its parent key too once nothing else is left in it.
    pub(super) fn delete() -> io::Result<()> {
        delete_key(MACHINE, PATH)?;
        let Some(parent) = trusted(
            MACHINE,
            PARENT,
            KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS | READ_CONTROL,
            is_trusted_parent_key,
        )?
        else {
            return Ok(());
        };
        let is_empty = parent.is_empty()?;
        drop(parent);
        if is_empty {
            delete_key(MACHINE, PARENT)?;
        }
        Ok(())
    }
}

type Check = fn(&str, &[KeyAce]) -> bool;

fn opened_or_created(
    parent: HKEY,
    name: &str,
    access: u32,
    security: &Descriptor,
    check: Check,
) -> io::Result<Key> {
    if let Some(key) = trusted(parent, name, access, check)? {
        return Ok(key);
    }
    drop(Key::create(parent, name, KEY_QUERY_VALUE, Some(security))?);
    trusted(parent, name, access, check)?
        .ok_or_else(|| denied("the helper account record is missing"))
}

/// The key `name` below `parent`, refused when it is a link or its owner and DACL fail
/// `check`.
fn trusted(parent: HKEY, name: &str, access: u32, check: Check) -> io::Result<Option<Key>> {
    let Some(key) = Key::open_unlinked(parent, name, access)? else {
        return Ok(None);
    };
    let (owner, entries) = key.security()?;
    if !check(&owner, &entries) {
        return Err(denied("the helper account record can be changed by others"));
    }
    Ok(Some(key))
}

fn denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
