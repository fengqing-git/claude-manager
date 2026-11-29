//! Removing every recorded helper when Claude Manager is uninstalled.

use std::io;

use super::super::account;
use super::record::Record;
use super::{PROVISIONING, denied, find, hidden, locate, lsa, sam};
use crate::helper_account_policy::{self as policy, RecordValue, Recorded};
use crate::windows::container::Sid;

/// What uninstalling removed: how many helpers went, and the fixed reason code of each helper
/// left because it couldn't be confirmed as this service's own or couldn't be removed.
#[derive(Debug, Default)]
pub struct Removed {
    pub accounts: usize,
    pub kept: Vec<&'static str>,
    /// The service's event log source couldn't be removed.
    pub is_event_source_kept: bool,
}

/// Why one helper was kept. The event log gets only this code, never an account or a SID.
#[derive(Clone, Copy)]
enum Kept {
    Record,
    Lookup,
    Changed,
    Account,
    Rights,
    SignInScreen,
}

impl Kept {
    fn code(self) -> &'static str {
        match self {
            Self::Record => "record_invalid",
            Self::Lookup => "lookup_failed",
            Self::Changed => "account_changed",
            Self::Account => "account_delete_failed",
            Self::Rights => "rights_remove_failed",
            Self::SignInScreen => "sign_in_screen_failed",
        }
    }

    fn of(self) -> impl FnOnce(io::Error) -> (Kept, io::Error) {
        move |error| (self, error)
    }
}

/// Removes every recorded helper, its rights and its sign-in screen entry, then the record.
/// An account is deleted only by its recorded SID under its derived name, or, when its
/// creation never finished, by the nonce it carries. Anything else is kept, with the record.
pub(crate) fn remove_all() -> io::Result<Removed> {
    let _serial = PROVISIONING
        .lock()
        .map_err(|_| io::Error::other("helper account lock is poisoned"))?;
    let Some(record) = Record::existing()? else {
        return Ok(Removed::default());
    };
    let machine = lsa::machine_domain()?;
    let computer = account::computer_name()?;
    let mut removed = Removed::default();
    for requester in record.requesters()? {
        match remove(&record, &requester, &machine, &computer) {
            Ok(()) => removed.accounts += 1,
            Err((kept, error)) => {
                removed.kept.push(kept.code());
                crate::windows::diagnostics::helper_removal_failure(kept.code(), &error);
            }
        }
    }
    if removed.kept.is_empty() {
        drop(record);
        Record::delete()?;
    }
    Ok(removed)
}

fn remove(
    record: &Record,
    requester: &str,
    machine: &str,
    computer: &str,
) -> Result<(), (Kept, io::Error)> {
    let name = policy::name(requester);
    match record
        .helper(requester, machine)
        .map_err(Kept::Record.of())?
    {
        None => Ok(()),
        Some(RecordValue::Helper(sid)) => remove_helper(&name, &sid, machine, computer),
        Some(RecordValue::Pending(nonce)) => remove_pending(&name, &nonce, machine),
    }
}

fn remove_helper(
    name: &str,
    sid: &str,
    machine: &str,
    computer: &str,
) -> Result<(), (Kept, io::Error)> {
    match find(sid, machine).map_err(Kept::Lookup.of())? {
        (Recorded::LocalUser, Some(account)) if account.user.eq_ignore_ascii_case(name) => {
            sam::delete(name).map_err(Kept::Account.of())?;
            remove_rights(sid)?;
            hidden::forget(name).map_err(Kept::SignInScreen.of())
        }
        (Recorded::Deleted, _) => {
            remove_rights(sid)?;
            // The name may belong to an unrelated account someone made since; its entry stays.
            match account::sid_of(&format!("{computer}\\{name}")) {
                Err(error) if account::is_unknown(&error) => {
                    hidden::forget(name).map_err(Kept::SignInScreen.of())
                }
                Ok(_) => Ok(()),
                Err(error) => Err((Kept::Lookup, error)),
            }
        }
        _ => Err((
            Kept::Changed,
            denied("the recorded helper account was changed"),
        )),
    }
}

/// A helper whose creation never finished: deleted only when it carries the recorded nonce.
fn remove_pending(name: &str, nonce: &str, machine: &str) -> Result<(), (Kept, io::Error)> {
    let found = match sam::info(name) {
        Ok(found) => found,
        Err(error) if sam::is_missing(&error) => return Ok(()),
        Err(error) => return Err((Kept::Lookup, error)),
    };
    policy::adopts_pending(nonce, &found.comment)
        .map_err(|refusal| (Kept::Changed, io::Error::from(refusal)))?;
    let identity = locate(name, machine).map_err(Kept::Lookup.of())?;
    sam::delete(name).map_err(Kept::Account.of())?;
    remove_rights(&identity.sid)?;
    hidden::forget(name).map_err(Kept::SignInScreen.of())
}

fn remove_rights(sid: &str) -> Result<(), (Kept, io::Error)> {
    Sid::text(sid)
        .and_then(|sid| lsa::remove_rights(&sid))
        .map_err(Kept::Rights.of())
}
