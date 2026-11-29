//! Which helper account failures company policy causes. Only these reach the app as "ask IT
//! to allow …"; anything else is an internal failure the app doesn't blame on policy.

/// Win32 and NetAPI errors that mean a policy refused creating or setting up the account:
/// access denied (an application-control or security product, or a changed ACL), a password
/// or account rule, or a group policy that disables the action.
pub(crate) fn is_policy_error(code: i32) -> bool {
    matches!(
        code,
        5       // ERROR_ACCESS_DENIED
        | 1260  // ERROR_ACCESS_DISABLED_BY_POLICY
        | 1325  // ERROR_PASSWORD_RESTRICTION
        | 1327  // ERROR_ACCOUNT_RESTRICTION
        | 2245 // NERR_PasswordTooShort: length, complexity or history
    )
}

/// `LsaLogonUser` results that mean a policy refused the helper's sign-in, as opposed to a
/// failure of the service itself.
pub(crate) fn is_policy_logon(status: u32) -> bool {
    matches!(
        status,
        0xC000_0022     // STATUS_ACCESS_DENIED
        | 0xC000_006E   // STATUS_ACCOUNT_RESTRICTION
        | 0xC000_006F   // STATUS_INVALID_LOGON_HOURS
        | 0xC000_0070   // STATUS_INVALID_WORKSTATION
        | 0xC000_0071   // STATUS_PASSWORD_EXPIRED
        | 0xC000_0072   // STATUS_ACCOUNT_DISABLED
        | 0xC000_015B   // STATUS_LOGON_TYPE_NOT_GRANTED
        | 0xC000_0193   // STATUS_ACCOUNT_EXPIRED
        | 0xC000_0224   // STATUS_PASSWORD_MUST_CHANGE
        | 0xC000_0234 // STATUS_ACCOUNT_LOCKED_OUT
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_refusals_by_policy_blame_company_policy() {
        for code in [5, 1260, 1325, 1327, 2245] {
            assert!(is_policy_error(code), "{code}");
        }
        // Bad arguments, missing privileges, a full disk and RPC failures are the service's own.
        for code in [0, 2, 87, 112, 1314, 1332, 1722, 2221, 2224, 2226] {
            assert!(!is_policy_error(code), "{code}");
        }
    }

    #[test]
    fn only_sign_in_rules_blame_company_policy_for_a_failed_logon() {
        for status in [
            0xC000_015B,
            0xC000_006E,
            0xC000_0072,
            0xC000_0234,
            0xC000_006F,
            0xC000_0070,
            0xC000_0193,
            0xC000_0071,
            0xC000_0224,
            0xC000_0022,
        ] {
            assert!(is_policy_logon(status), "{status:x}");
        }
        // No such user, missing TCB privilege, an unknown package, out of memory, bad buffers.
        for status in [
            0,
            0xC000_0064,
            0xC000_0061,
            0xC000_00FE,
            0xC000_0017,
            0xC000_000D,
            0xC000_0001,
        ] {
            assert!(!is_policy_logon(status), "{status:x}");
        }
    }
}
