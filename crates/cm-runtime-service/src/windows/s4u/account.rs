#![allow(unsafe_code)]

use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Security::{LookupAccountNameW, LookupAccountSidW, SidTypeUser};
use windows_sys::Win32::System::WindowsProgramming::GetComputerNameW;

use super::super::{container::Sid, identity::sid_text};
use crate::helper_account_policy::Requester;

pub(super) struct Account {
    pub(super) user: String,
    pub(super) domain: String,
}

/// Whom the guest's S4U logon is for: the requester itself, or the helper bound to it.
pub(super) struct Identity {
    pub(super) sid: String,
    pub(super) account: Account,
}

/// Local accounts log on themselves, exactly as before. Only a SID that is positively not of
/// this computer (a domain or Microsoft Entra ID user) runs as its helper account, or, in a
/// `helper-test` build started with its switch, a local account too.
pub(super) fn resolve(requester: &str) -> io::Result<Identity> {
    let helper = super::helper::machine_domain().ok().filter(|machine| {
        match crate::helper_account_policy::requester(requester, machine) {
            Some(Requester::Helper) => true,
            Some(Requester::Local) => crate::helper_test::is_forced(),
            None => false,
        }
    });
    match helper {
        Some(machine) => super::helper::prepare(requester, &machine),
        None => Ok(Identity {
            sid: requester.to_owned(),
            account: local_account(requester)?,
        }),
    }
}

pub(super) fn local_account(user_sid: &str) -> io::Result<Account> {
    let (user, domain, kind) = lookup(&Sid::text(user_sid)?)?;
    if kind != SidTypeUser {
        return Err(super::denied("requester is not a user account"));
    }
    if !domain.eq_ignore_ascii_case(&computer_name()?) {
        return Err(super::denied("S4U requires a local-machine account"));
    }
    let (sid, kind) = sid_of(&format!("{domain}\\{user}"))?;
    if kind != SidTypeUser || sid != user_sid {
        return Err(super::denied("resolved account differs from requester"));
    }
    Ok(Account { user, domain })
}

/// The account name, domain and kind of `sid`. A SID Windows doesn't know fails with
/// `ERROR_NONE_MAPPED`.
pub(super) fn lookup(sid: &Sid) -> io::Result<(String, String, i32)> {
    let mut name_size = 0;
    let mut domain_size = 0;
    let mut kind = 0;
    // SAFETY: this documented size query writes only the supplied lengths.
    unsafe {
        LookupAccountSidW(
            null(),
            sid.pointer(),
            null_mut(),
            &mut name_size,
            null_mut(),
            &mut domain_size,
            &mut kind,
        );
    }
    if !(1..=32768).contains(&name_size) || !(1..=32768).contains(&domain_size) {
        return Err(io::Error::last_os_error());
    }
    let mut name = vec![0u16; name_size as usize];
    let mut domain = vec![0u16; domain_size as usize];
    // SAFETY: both buffers have exactly the sizes returned by Windows.
    if unsafe {
        LookupAccountSidW(
            null(),
            sid.pointer(),
            name.as_mut_ptr(),
            &mut name_size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok((terminated(&name)?, terminated(&domain)?, kind))
}

/// The SID and kind of the qualified account name `full` (`DOMAIN\name`).
pub(super) fn sid_of(full: &str) -> io::Result<(String, i32)> {
    let full = super::super::files::wide(std::ffi::OsStr::new(full))?;
    let mut sid_size = 0;
    let mut domain_size = 0;
    let mut kind = 0;
    // SAFETY: the terminated account name is a fixed, qualified name.
    unsafe {
        LookupAccountNameW(
            null(),
            full.as_ptr(),
            null_mut(),
            &mut sid_size,
            null_mut(),
            &mut domain_size,
            &mut kind,
        );
    }
    if sid_size == 0 {
        let error = io::Error::last_os_error();
        if is_unknown(&error) {
            return Err(error);
        }
    }
    if !(8..=68).contains(&sid_size) || domain_size > 32768 {
        return Err(super::denied("invalid resolved account SID size"));
    }
    let mut roundtrip = vec![0usize; (sid_size as usize).div_ceil(size_of::<usize>())];
    let mut round_domain = vec![0u16; (domain_size as usize).max(1)];
    // SAFETY: the SID and domain outputs have the queried capacities.
    if unsafe {
        LookupAccountNameW(
            null(),
            full.as_ptr(),
            roundtrip.as_mut_ptr().cast(),
            &mut sid_size,
            round_domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok((sid_text(roundtrip.as_mut_ptr().cast())?, kind))
}

pub(super) fn computer_name() -> io::Result<String> {
    let mut computer = vec![0u16; 256];
    let mut computer_size = computer.len() as u32;
    // SAFETY: the bounded output buffer and its size remain live.
    if unsafe { GetComputerNameW(computer.as_mut_ptr(), &mut computer_size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    String::from_utf16(&computer[..computer_size as usize]).map_err(io::Error::other)
}

pub(super) fn is_user(kind: i32) -> bool {
    kind == SidTypeUser
}

/// Whether a lookup failed because Windows knows no such account.
pub(super) fn is_unknown(error: &io::Error) -> bool {
    error.raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_NONE_MAPPED as i32)
}

fn terminated(value: &[u16]) -> io::Result<String> {
    let end = value
        .iter()
        .position(|unit| *unit == 0)
        .ok_or_else(|| super::denied("unterminated account name"))?;
    if end == 0 {
        return Err(super::denied("empty account name"));
    }
    String::from_utf16(&value[..end]).map_err(io::Error::other)
}
