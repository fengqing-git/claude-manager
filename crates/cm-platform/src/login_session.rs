//! The login this process runs in (see [`cm_model::LoginSession`]).

use cm_model::LoginSession;

/// This process's macOS audit session; `None` elsewhere or when the system does not say.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn login_session() -> Option<LoginSession> {
    /// `struct au_tid_addr` from `<bsm/audit.h>`.
    #[repr(C)]
    struct TerminalAddress {
        port: i32,
        kind: u32,
        address: [u32; 4],
    }

    /// `struct auditinfo_addr` from `<bsm/audit.h>`.
    #[repr(C)]
    struct AuditInfo {
        user: u32,
        mask: [u32; 2],
        terminal: TerminalAddress,
        session: i32,
        flags: u64,
    }

    /// `AU_SESSION_FLAG_HAS_GRAPHIC_ACCESS`.
    const HAS_GRAPHIC_ACCESS: u64 = 0x0010;

    unsafe extern "C" {
        fn getaudit_addr(info: *mut AuditInfo, length: libc::c_int) -> libc::c_int;
    }

    let mut info = std::mem::MaybeUninit::<AuditInfo>::zeroed();
    let length = libc::c_int::try_from(std::mem::size_of::<AuditInfo>()).ok()?;
    // SAFETY: `info` is valid for writes of `length` bytes, the size of the struct the call
    // fills in; it only reads this process's own audit state.
    if unsafe { getaudit_addr(info.as_mut_ptr(), length) } != 0 {
        return None;
    }
    // SAFETY: the call succeeded and filled the zeroed struct, whose fields are plain integers.
    let info = unsafe { info.assume_init() };
    Some(LoginSession {
        id: info.session,
        is_graphical: info.flags & HAS_GRAPHIC_ACCESS != 0,
    })
}

#[cfg(not(target_os = "macos"))]
pub fn login_session() -> Option<LoginSession> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn names_this_processs_session() {
        let session = login_session().expect("every macOS process has an audit session");
        assert!(session.id > 0, "{session:?}");
        assert_eq!(login_session(), Some(session), "it never changes");
    }
}
