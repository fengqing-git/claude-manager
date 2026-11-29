//! The hidden local account that runs Linux for a domain or Microsoft Entra ID user
//! (`crate::helper_account_policy` has the rules).

use std::io;
use std::sync::Mutex;

use super::account::{self, Account, Identity};
use crate::helper_account_policy::{self as policy, Plan, RecordValue, Recorded};
use crate::startup_diagnostics::{StartupStage, stage};
use crate::windows::container::Sid;

mod hidden;
mod lsa;
mod platform;
mod record;
mod removal;
mod sam;

pub(super) use lsa::machine_domain;
use record::Record;
pub use removal::Removed;
pub(crate) use removal::remove_all;

/// One provisioning at a time: two accounts of one user start in parallel.
static PROVISIONING: Mutex<()> = Mutex::new(());

fn fill(bytes: &mut [u8]) -> io::Result<()> {
    getrandom::fill(bytes).map_err(io::Error::other)
}

/// Marks a failure that company policy caused, so the app says what IT has to allow. Any
/// other failure stays the service's own and is not blamed on policy.
fn by_policy<T>(result: io::Result<T>) -> io::Result<T> {
    match result {
        Err(error) if error.raw_os_error().is_some_and(policy::is_policy_error) => {
            Err(error).at(stage::HELPER_REFUSED)
        }
        other => other,
    }
}

/// The helper bound to `requester`, created the first time and checked every time.
pub(super) fn prepare(requester: &str, machine: &str) -> io::Result<Identity> {
    let _serial = PROVISIONING
        .lock()
        .map_err(|_| io::Error::other("helper account lock is poisoned"))?;
    policy::admits_platform(platform::product_type()?)
        .map_err(io::Error::from)
        .at(stage::HELPER_PLATFORM)?;
    let record = Record::open().at(stage::READ_HELPER)?;
    let name = policy::name(requester);
    let identity = match record.helper(requester, machine).at(stage::READ_HELPER)? {
        None => create(requester, &name, machine, &record, None)?,
        Some(RecordValue::Pending(nonce)) => recover(requester, &name, &nonce, machine, &record)?,
        Some(RecordValue::Helper(sid)) => {
            let (state, found) = find(&sid, machine).at(stage::READ_HELPER)?;
            match (
                policy::plan(state)
                    .map_err(io::Error::from)
                    .at(stage::ADOPT_HELPER)?,
                found,
            ) {
                (Plan::Reuse, Some(account)) => Identity { sid, account },
                (Plan::Create, _) => {
                    lsa::remove_rights(&Sid::text(&sid)?).at(stage::CREATE_HELPER)?;
                    create(requester, &name, machine, &record, Some(&sid))?
                }
                (Plan::Reuse, None) => {
                    return Err(denied("helper account record is inconsistent"))
                        .at(stage::READ_HELPER);
                }
            }
        }
    };
    configure(&identity).at(stage::CONFIGURE_HELPER)?;
    Ok(identity)
}

/// What the recorded `sid` is now, with its current name when it is a local user.
fn find(sid: &str, machine: &str) -> io::Result<(Recorded, Option<Account>)> {
    match account::lookup(&Sid::text(sid)?) {
        Ok((user, domain, kind)) => {
            let is_local = domain.eq_ignore_ascii_case(&account::computer_name()?)
                && policy::belongs_to(sid, machine);
            let state = policy::recorded_state(kind, is_local);
            Ok((
                state,
                (state == Recorded::LocalUser).then_some(Account { user, domain }),
            ))
        }
        Err(error) if account::is_unknown(&error) => Ok((Recorded::Deleted, None)),
        Err(error) => Err(error),
    }
}

/// Creates the helper under its derived name. The record notes a fresh nonce first and the
/// account carries it, so a start that stops halfway can tell the account is its own. A name
/// already taken is never adopted, and an account this call made that can't be recorded is
/// removed again. `previous` is what the record said before (a deleted helper's SID), put
/// back whenever no new account came of this.
fn create(
    requester: &str,
    name: &str,
    machine: &str,
    record: &Record,
    previous: Option<&str>,
) -> io::Result<Identity> {
    let nonce = policy::nonce(fill).at(stage::CREATE_HELPER)?;
    record
        .set_pending(requester, &nonce)
        .at(stage::RECORD_HELPER)?;
    let password = policy::password(name, fill).at(stage::CREATE_HELPER)?;
    let is_created = by_policy(sam::add(name, &password, &policy::pending_comment(&nonce)))
        .at(stage::CREATE_HELPER);
    drop(password);
    let is_created = match is_created {
        Ok(is_created) => is_created,
        Err(error) => {
            restore(requester, record, previous);
            return Err(error);
        }
    };
    if let Err(refusal) = policy::created(!is_created) {
        restore(requester, record, previous);
        return Err(io::Error::from(refusal)).at(stage::ADOPT_HELPER);
    }
    let finished = locate(name, machine)
        .at(stage::CREATE_HELPER)
        .and_then(|identity| finish(requester, record, identity));
    if finished.is_err() {
        // An account that can't be deleted keeps its nonce, so the next start adopts it.
        match sam::delete(name) {
            Ok(()) => restore(requester, record, previous),
            Err(error) => crate::windows::diagnostics::cleanup_failure(
                "unrecorded Linux helper account",
                &error,
            ),
        }
    }
    finished
}

/// A start that stopped between creating the account and recording it left a nonce. The
/// account is adopted only when its comment carries that same nonce.
fn recover(
    requester: &str,
    name: &str,
    nonce: &str,
    machine: &str,
    record: &Record,
) -> io::Result<Identity> {
    let found = match sam::info(name) {
        Ok(found) => found,
        Err(error) if sam::is_missing(&error) => {
            return create(requester, name, machine, record, None);
        }
        Err(error) => return Err(error).at(stage::READ_HELPER),
    };
    policy::adopts_pending(nonce, &found.comment)
        .map_err(io::Error::from)
        .at(stage::ADOPT_HELPER)?;
    let identity = locate(name, machine).at(stage::CREATE_HELPER)?;
    finish(requester, record, identity)
}

/// Records the new helper's SID and clears the nonce from its comment.
fn finish(requester: &str, record: &Record, identity: Identity) -> io::Result<Identity> {
    record
        .set(requester, &identity.sid)
        .at(stage::RECORD_HELPER)?;
    by_policy(sam::set_comment(&identity.account.user, policy::COMMENT))
        .at(stage::CONFIGURE_HELPER)?;
    Ok(identity)
}

/// Puts back what the record said before a creation that made no account.
fn restore(requester: &str, record: &Record, previous: Option<&str>) {
    let restored = match previous {
        Some(sid) => record.set(requester, sid),
        None => record.remove(requester),
    };
    if let Err(error) = restored {
        crate::windows::diagnostics::cleanup_failure("Linux helper account record", &error);
    }
}

/// The account just created as `name`, which must be a user of this computer.
fn locate(name: &str, machine: &str) -> io::Result<Identity> {
    let computer = account::computer_name()?;
    let (sid, kind) = account::sid_of(&format!("{computer}\\{name}"))?;
    if !account::is_user(kind) || !policy::belongs_to(&sid, machine) {
        return Err(denied(
            "the new helper account is not a user of this computer",
        ));
    }
    Ok(Identity {
        sid,
        account: Account {
            user: name.to_owned(),
            domain: computer,
        },
    })
}

/// Keeps the helper a plain, hidden user that signs in only as a batch job. Run on every
/// start, so a change someone or a policy made is undone before Linux runs: a helper taken
/// out of Users is put back first, and only then must it be a plain user.
fn configure(identity: &Identity) -> io::Result<()> {
    let name = &identity.account.user;
    let sid = Sid::text(&identity.sid)?;
    by_policy(sam::join_users(&sid))?;
    let found = sam::info(name)?;
    policy::admits_privilege(found.privilege)
        .map_err(io::Error::from)
        .at(stage::VERIFY_HELPER)?;
    let direct = sam::direct_groups(name)?;
    policy::admits_memberships(&direct)
        .map_err(io::Error::from)
        .at(stage::VERIFY_HELPER)?;
    let repaired = policy::repaired_flags(found.flags);
    if repaired != found.flags {
        by_policy(sam::set_flags(name, repaired))?;
    }
    if found.comment != policy::COMMENT {
        by_policy(sam::set_comment(name, policy::COMMENT))?;
    }
    by_policy(lsa::set_sign_in_rights(&sid))?;
    by_policy(hidden::hide(name))
}

fn denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
