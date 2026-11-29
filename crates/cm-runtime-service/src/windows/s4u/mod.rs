#![allow(unsafe_code)]

use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};

use uuid::Uuid;
use windows_sys::Win32::Foundation::{HANDLE, LUID};
use windows_sys::Win32::Security::AllocateLocallyUniqueId;
use windows_sys::Win32::Security::Authentication::Identity::{
    LsaNtStatusToWinError, SECURITY_LOGON_TYPE,
};

use super::{Peer, container::Sid};
use crate::s4u_policy::RestrictedTokenPolicy;
use crate::startup_diagnostics::{StartupStage, stage};

mod account;
mod helper;
mod logon;
mod privilege;
mod security;
mod token;

pub use helper::Removed;
pub(super) use helper::remove_all as remove_helpers;

pub(super) struct RestrictedMetadata {
    pub(super) logon: Sid,
    pub(super) authentication_id: LUID,
    pub(super) policy: RestrictedTokenPolicy,
}

pub(super) struct Prepared {
    pub(super) account: Sid,
    pub(super) assets: Sid,
    pub(super) token: OwnedHandle,
    pub(super) metadata: RestrictedMetadata,
}

pub(super) fn prepare(
    peer: &Peer,
    account: Uuid,
    domain: crate::container::GuestKind,
) -> io::Result<Prepared> {
    let identity = account::resolve(&peer.sid).at(stage::RESOLVE_ACCOUNT)?;
    let mut identifier = LUID::default();
    // SAFETY: this output receives a unique locally allocated identifier.
    if unsafe { AllocateLocallyUniqueId(&mut identifier) } == 0 {
        return Err(io::Error::last_os_error()).at(stage::ALLOCATE_LOGON);
    }
    let logon = crate::s4u_policy::logon_sid(identifier.LowPart, identifier.HighPart);
    let policy = match domain {
        crate::container::GuestKind::Linux => {
            RestrictedTokenPolicy::new(&peer.sid, &identity.sid, account, logon)?
        }
    };
    let account = Sid::text(&policy.account)?;
    let assets = Sid::text(&policy.assets)?;
    let logon = Sid::text(&policy.logon)?;
    let (kind, network) = if policy.has_helper() {
        (
            SECURITY_LOGON_TYPE::Batch,
            Some(Sid::text(crate::s4u_policy::NETWORK)?),
        )
    } else {
        (SECURITY_LOGON_TYPE::Network, None)
    };
    let created = logon::create(
        &identity.account,
        kind,
        &account,
        &assets,
        &logon,
        network.as_ref(),
    );
    let created = match created {
        Err(error) if policy.has_helper() && logon::refused_by_policy(&error) => {
            Err(error).at(stage::HELPER_LOGON)
        }
        // LSA may refuse the added NETWORK group; that stays a failure of its own, never a
        // logon without it.
        Err(error) if policy.has_helper() => Err(error).at(stage::HELPER_BATCH_LOGON),
        created => created,
    };
    let (original, authentication_id) = created.at(stage::CREATE_LOGON)?;
    let actual = token::authentication(original.as_raw_handle())?;
    let peer_authentication = token::authentication(peer.token.as_raw_handle())?;
    if token::user(original.as_raw_handle())? != policy.user
        || key(actual) != key(authentication_id)
        || key(actual) == key(peer_authentication)
    {
        return Err(denied("guest S4U identity differs from the request"))
            .at(stage::VERIFY_IDENTITY);
    }
    if policy.has_helper() {
        let groups = token::memberships(original.as_raw_handle())?;
        if !crate::helper_account_policy::has_helper_logon_groups(&groups) {
            return Err(denied("guest helper logon lacks BATCH or NETWORK"))
                .at(stage::VERIFY_HELPER_LOGON);
        }
        crate::helper_account_policy::admits_groups(&groups)
            .map_err(io::Error::from)
            .at(stage::VERIFY_HELPER_GROUPS)?;
    }
    let restricted =
        token::restrict(original.as_raw_handle(), &policy).at(stage::RESTRICT_TOKEN)?;
    let metadata = RestrictedMetadata {
        logon,
        authentication_id,
        policy,
    };
    verify(restricted.as_raw_handle(), peer, &metadata).at(stage::VERIFY_TOKEN)?;
    Ok(Prepared {
        account,
        assets,
        token: restricted,
        metadata,
    })
}

pub(super) fn verify(token: HANDLE, peer: &Peer, metadata: &RestrictedMetadata) -> io::Result<()> {
    if metadata.policy.requester != peer.sid {
        return Err(denied("guest token requester changed"));
    }
    security::verify(token, &metadata.policy).at(stage::VERIFY_TOKEN_ACCESS)?;
    metadata
        .policy
        .verify(&token::snapshot(token)?, key(metadata.authentication_id))
}

pub(super) fn verify_child(
    process: HANDLE,
    token: HANDLE,
    peer: &Peer,
    metadata: &RestrictedMetadata,
) -> io::Result<()> {
    crate::s4u_policy::admit_child(
        || security::harden(token, &metadata.policy).at(stage::HARDEN_TOKEN),
        || verify(token, peer, metadata),
        || security::publish_process(process, &metadata.policy).at(stage::PUBLISH_PROCESS),
    )
}

fn key(luid: LUID) -> (u32, i32) {
    (luid.LowPart, luid.HighPart)
}

fn nt(status: i32) -> io::Result<()> {
    if status >= 0 {
        return Ok(());
    }
    // SAFETY: this converts the native failure without altering any security state.
    Err(io::Error::from_raw_os_error(
        unsafe { LsaNtStatusToWinError(status) } as i32,
    ))
}

fn denied(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, message)
}
