use std::collections::HashSet;
use std::io;

use uuid::Uuid;

pub(crate) const ENABLED: u32 = 4;
pub(crate) const DENY_ONLY: u32 = 0x10;
pub(crate) const INTEGRITY: u32 = 0x20;
pub(crate) const LOGON_ID: u32 = 0xc000_0000;
pub(crate) const LOW_INTEGRITY: &str = "S-1-16-4096";
pub(crate) const USERS: &str = "S-1-5-32-545";
pub(crate) const EVERYONE: &str = "S-1-1-0";
pub(crate) const AUTHENTICATED_USERS: &str = "S-1-5-11";
pub(crate) const SYSTEM: &str = "S-1-5-18";
pub(crate) const BATCH: &str = "S-1-5-3";
pub(crate) const NETWORK: &str = "S-1-5-2";
const PROCESS_QUERY_LIMITED: u32 = 0x1000;
const GENERIC_ALL: u32 = 0x1000_0000;
const TOKEN_ALL_ACCESS: u32 = 0x000f_01ff;
const PROCESS_ALL_ACCESS: u32 = 0x001f_ffff;

#[derive(Clone, Debug)]
pub(crate) struct RestrictedTokenPolicy {
    /// The authenticated daemon user: it keys the account SIDs and may query the process.
    pub(crate) requester: String,
    /// The token's user: the requester itself, or the local helper account bound to it.
    pub(crate) user: String,
    pub(crate) account: String,
    pub(crate) assets: String,
    pub(crate) logon: String,
}

#[derive(Clone, Debug)]
pub(crate) struct TokenGroup {
    pub(crate) sid: String,
    pub(crate) attributes: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct ObjectAce {
    pub(crate) sid: String,
    pub(crate) mask: u32,
    pub(crate) flags: u8,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct TokenSnapshot {
    pub(crate) user: String,
    pub(crate) user_attributes: u32,
    pub(crate) authentication_id: (u32, i32),
    pub(crate) session: u32,
    pub(crate) kind: i32,
    pub(crate) app_container: u32,
    pub(crate) integrity: String,
    pub(crate) groups: Vec<TokenGroup>,
    pub(crate) restricting: Vec<TokenGroup>,
    pub(crate) privileges: Vec<String>,
}

impl RestrictedTokenPolicy {
    /// `user` is `requester` for a local account, or the helper account that runs Linux for
    /// it. Account SIDs always derive from the requester, so a helper never joins two users.
    pub(crate) fn new(
        requester: &str,
        user: &str,
        account: Uuid,
        logon: String,
    ) -> io::Result<Self> {
        if requester.is_empty()
            || requester == SYSTEM
            || user.is_empty()
            || user == SYSTEM
            || (user != requester && !(is_user_sid(requester) && is_local_shape(user)))
            || account.is_nil()
            || !valid_logon_sid(&logon)
        {
            return Err(denied());
        }
        Ok(Self {
            requester: requester.to_owned(),
            user: user.to_owned(),
            account: account_sid(requester, account),
            assets: assets_sid(),
            logon,
        })
    }

    pub(crate) fn has_helper(&self) -> bool {
        self.user != self.requester
    }

    pub(crate) fn allowed(&self) -> [&str; 6] {
        [
            &self.account,
            &self.assets,
            USERS,
            EVERYONE,
            AUTHENTICATED_USERS,
            &self.logon,
        ]
    }

    pub(crate) fn private_object_sddl(&self) -> io::Result<String> {
        if !valid_logon_sid(&self.logon) {
            return Err(denied());
        }
        Ok(format!("O:SYG:SYD:P(A;;GA;;;SY)(A;;GA;;;{})", self.logon))
    }

    pub(crate) fn process_sddl(&self) -> io::Result<String> {
        if !is_user_sid(&self.requester) {
            return Err(denied());
        }
        Ok(format!(
            "{}(A;;0x{PROCESS_QUERY_LIMITED:x};;;{})",
            self.private_object_sddl()?,
            self.requester
        ))
    }

    pub(crate) fn verify_token_security(
        &self,
        owner: &str,
        protected: bool,
        entries: &[ObjectAce],
    ) -> io::Result<()> {
        self.verify_object_security(owner, protected, entries, TOKEN_ALL_ACCESS, false)
    }

    pub(crate) fn verify_process_security(
        &self,
        owner: &str,
        protected: bool,
        entries: &[ObjectAce],
    ) -> io::Result<()> {
        self.verify_object_security(owner, protected, entries, PROCESS_ALL_ACCESS, true)
    }

    fn verify_object_security(
        &self,
        owner: &str,
        protected: bool,
        entries: &[ObjectAce],
        full_access: u32,
        public_query: bool,
    ) -> io::Result<()> {
        if owner != SYSTEM || !protected || entries.len() != if public_query { 3 } else { 2 } {
            return Err(denied());
        }
        let mut seen = HashSet::new();
        for entry in entries {
            let valid_mask = if public_query && entry.sid == self.requester {
                entry.mask == PROCESS_QUERY_LIMITED
            } else {
                [SYSTEM, &self.logon].contains(&entry.sid.as_str())
                    && [GENERIC_ALL, full_access].contains(&entry.mask)
            };
            if !valid_mask || !seen.insert(entry.sid.as_str()) || entry.flags != 0 {
                return Err(denied());
            }
        }
        Ok(())
    }

    pub(crate) fn disables(&self, group: &TokenGroup) -> bool {
        !self.allowed().contains(&group.sid.as_str())
            && !(group.attributes & INTEGRITY != 0 && group.sid.starts_with("S-1-16-"))
    }

    pub(crate) fn verify(
        &self,
        token: &TokenSnapshot,
        authentication_id: (u32, i32),
    ) -> io::Result<()> {
        if token.user != self.user
            || token.user_attributes & DENY_ONLY == 0
            || token.user_attributes & ENABLED != 0
            || token.authentication_id != authentication_id
            || token.session != 0
            || token.kind != 1
            || token.app_container != 0
            || token.integrity != LOW_INTEGRITY
            || token
                .privileges
                .iter()
                .any(|name| name != "SeChangeNotifyPrivilege")
        {
            return Err(denied());
        }
        let allowed = self.allowed();
        let mut seen = HashSet::new();
        for group in &token.groups {
            if !seen.insert(group.sid.as_str()) {
                return Err(denied());
            }
            if group.sid == LOW_INTEGRITY && group.attributes & INTEGRITY != 0 {
                continue;
            }
            if allowed.contains(&group.sid.as_str()) {
                if group.attributes & ENABLED == 0 || group.attributes & DENY_ONLY != 0 {
                    return Err(denied());
                }
                if group.sid == self.logon && group.attributes & LOGON_ID != LOGON_ID {
                    return Err(denied());
                }
            } else if group.attributes & DENY_ONLY == 0 || group.attributes & ENABLED != 0 {
                return Err(denied());
            }
        }
        if allowed.iter().any(|sid| !seen.contains(sid)) {
            return Err(denied());
        }
        // A helper's batch logon carries NETWORK too, so NETWORK deny ACEs apply to it as to
        // a local requester's network logon; every group outside `allowed` is deny-only above.
        if self.has_helper() && [BATCH, NETWORK].iter().any(|sid| !seen.contains(sid)) {
            return Err(denied());
        }
        let mut restricted = HashSet::new();
        for group in &token.restricting {
            if !allowed.contains(&group.sid.as_str())
                || !restricted.insert(group.sid.as_str())
                || group.attributes & ENABLED == 0
                || group.attributes & DENY_ONLY != 0
            {
                return Err(denied());
            }
        }
        if restricted.len() != allowed.len() {
            return Err(denied());
        }
        Ok(())
    }
}

pub(crate) fn account_sid(user: &str, account: Uuid) -> String {
    cm_platform::windows_linux_account_sid(user, account)
}

pub(crate) fn assets_sid() -> String {
    cm_platform::windows_linux_assets_sid()
}

/// A SID a person signs in with: a local or Active Directory account (`S-1-5-21-…`) or a
/// Microsoft Entra ID account (`S-1-12-1-…`), each with four more subauthorities.
pub(crate) fn is_user_sid(sid: &str) -> bool {
    is_local_shape(sid) || has_subauthorities(sid, "S-1-12-1-", 4)
}

/// The shape of a local or Active Directory account SID; which machine or domain it belongs
/// to is asked of Windows.
fn is_local_shape(sid: &str) -> bool {
    has_subauthorities(sid, "S-1-5-21-", 4)
}

fn has_subauthorities(sid: &str, prefix: &str, count: usize) -> bool {
    sid.strip_prefix(prefix).is_some_and(|rest| {
        rest.split('-').count() == count && rest.split('-').all(valid_subauthority)
    })
}

pub(crate) fn logon_sid(low: u32, high: i32) -> String {
    format!("S-1-5-5-{}-{low}", high as u32)
}

fn valid_logon_sid(value: &str) -> bool {
    let Some(suffix) = value.strip_prefix("S-1-5-5-") else {
        return false;
    };
    let Some((high, low)) = suffix.split_once('-') else {
        return false;
    };
    [high, low].into_iter().all(valid_subauthority)
}

fn valid_subauthority(value: &str) -> bool {
    value
        .parse::<u32>()
        .is_ok_and(|number| number.to_string() == value)
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "Linux security token differs from policy",
    )
}

pub(crate) fn admit_child(
    harden: impl FnOnce() -> io::Result<()>,
    verify: impl FnOnce() -> io::Result<()>,
    publish: impl FnOnce() -> io::Result<()>,
) -> io::Result<()> {
    harden()?;
    verify()?;
    publish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recreated_primary_tokens_are_hardened_before_verification() {
        let steps = std::cell::RefCell::new(Vec::new());
        admit_child(
            || {
                steps.borrow_mut().push("harden recreated token");
                Ok(())
            },
            || {
                steps.borrow_mut().push("verify exact policy");
                Ok(())
            },
            || {
                steps.borrow_mut().push("publish query-only access");
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(
            *steps.borrow(),
            [
                "harden recreated token",
                "verify exact policy",
                "publish query-only access"
            ]
        );
        let verified = std::cell::Cell::new(false);
        assert!(
            admit_child(
                || Err(io::Error::from(io::ErrorKind::PermissionDenied)),
                || {
                    verified.set(true);
                    Ok(())
                },
                || panic!("failed hardening must not publish the process"),
            )
            .is_err()
        );
        assert!(!verified.get());
        assert!(
            admit_child(
                || Ok(()),
                || Err(denied()),
                || panic!("failed verification must not publish the process"),
            )
            .is_err()
        );
        assert!(admit_child(|| Ok(()), || Ok(()), || Err(denied())).is_err());
    }

    const LOCAL: &str = "S-1-5-21-1-2-3-1001";
    const DOMAIN: &str = "S-1-5-21-7-8-9-1105";
    const ENTRA: &str = "S-1-12-1-11-22-33-44";
    const HELPER: &str = "S-1-5-21-1-2-3-1009";

    fn policy() -> RestrictedTokenPolicy {
        RestrictedTokenPolicy::new(LOCAL, LOCAL, Uuid::from_u128(1), logon_sid(42, 0)).unwrap()
    }

    fn helper_policy(requester: &str) -> RestrictedTokenPolicy {
        RestrictedTokenPolicy::new(requester, HELPER, Uuid::from_u128(1), logon_sid(42, 0)).unwrap()
    }

    fn valid(policy: &RestrictedTokenPolicy) -> TokenSnapshot {
        let mut groups: Vec<_> = policy
            .allowed()
            .into_iter()
            .map(|sid| TokenGroup {
                sid: sid.to_owned(),
                attributes: if sid == policy.logon {
                    LOGON_ID | 7
                } else {
                    ENABLED
                },
            })
            .collect();
        let restricting = groups.clone();
        for sid in ["S-1-5-32-544", NETWORK] {
            groups.push(TokenGroup {
                sid: sid.to_owned(),
                attributes: DENY_ONLY,
            });
        }
        if policy.has_helper() {
            groups.push(TokenGroup {
                sid: BATCH.to_owned(),
                attributes: DENY_ONLY,
            });
        }
        groups.push(TokenGroup {
            sid: LOW_INTEGRITY.to_owned(),
            attributes: INTEGRITY | 0x40,
        });
        TokenSnapshot {
            user: policy.user.clone(),
            user_attributes: DENY_ONLY,
            authentication_id: (17, 0),
            session: 0,
            kind: 1,
            app_container: 0,
            integrity: LOW_INTEGRITY.to_owned(),
            groups,
            restricting,
            privileges: vec!["SeChangeNotifyPrivilege".to_owned()],
        }
    }

    #[test]
    fn account_keys_are_stable_separate_and_not_appcontainer_sids() {
        let policy = policy();
        assert_eq!(
            policy.account,
            account_sid(&policy.user, Uuid::from_u128(1))
        );
        assert_ne!(
            policy.account,
            account_sid(&policy.user, Uuid::from_u128(2))
        );
        assert_ne!(
            policy.account,
            account_sid("S-1-5-21-1-2-3-1002", Uuid::from_u128(1))
        );
        assert_ne!(policy.account, policy.assets);
        assert_eq!(policy.assets, assets_sid());
        assert_eq!(
            policy.account,
            "S-1-5-21-1064468230-190245941-1222831367-2511517261"
        );
        assert_eq!(
            policy.assets,
            "S-1-5-21-1000669800-670510069-1248252867-579514687"
        );
        assert!(policy.account.starts_with("S-1-5-21-"));
        assert_eq!(policy.account.split('-').count(), 8);
    }

    #[test]
    fn requester_can_only_query_a_system_owned_linux_process() {
        let policy = policy();
        assert_eq!(
            policy.process_sddl().unwrap(),
            "O:SYG:SYD:P(A;;GA;;;SY)(A;;GA;;;S-1-5-5-0-42)(A;;0x1000;;;S-1-5-21-1-2-3-1001)"
        );
        assert_eq!(
            policy.private_object_sddl().unwrap(),
            "O:SYG:SYD:P(A;;GA;;;SY)(A;;GA;;;S-1-5-5-0-42)"
        );
        let forbidden = 0x0001 | 0x0002 | 0x0008 | 0x0010 | 0x0020 | 0x0040 | 0x000c_0000;
        assert_eq!(PROCESS_QUERY_LIMITED & forbidden, 0);
        let mut invalid = policy.clone();
        invalid.requester.push_str(")(A;;GA;;;WD)");
        assert!(invalid.process_sddl().is_err());
        invalid = policy;
        invalid.logon.push_str(")(A;;GA;;;WD)");
        assert!(invalid.private_object_sddl().is_err());
    }

    #[test]
    fn a_helper_runs_the_token_but_the_requester_keeps_the_keys_and_the_query_grant() {
        for requester in [DOMAIN, ENTRA] {
            let policy = helper_policy(requester);
            assert!(policy.has_helper());
            assert_eq!(policy.user, HELPER);
            assert_eq!(policy.account, account_sid(requester, Uuid::from_u128(1)));
            assert_ne!(policy.account, account_sid(HELPER, Uuid::from_u128(1)));
            assert_eq!(
                policy.process_sddl().unwrap(),
                format!("O:SYG:SYD:P(A;;GA;;;SY)(A;;GA;;;S-1-5-5-0-42)(A;;0x1000;;;{requester})")
            );
            let token = valid(&policy);
            assert!(policy.verify(&token, (17, 0)).is_ok());
            let mut requester_token = token;
            requester_token.user = requester.to_owned();
            assert!(policy.verify(&requester_token, (17, 0)).is_err());
            assert!(!policy.allowed().contains(&HELPER));
            assert!(!policy.allowed().contains(&requester));
        }
        assert!(!policy().has_helper());
    }

    #[test]
    fn a_helper_token_keeps_batch_and_network_both_deny_only() {
        let helper = helper_policy(DOMAIN);
        for sid in [BATCH, NETWORK] {
            let mut missing = valid(&helper);
            missing.groups.retain(|group| group.sid != sid);
            assert!(helper.verify(&missing, (17, 0)).is_err(), "{sid}");
            let mut enabled = valid(&helper);
            enabled
                .groups
                .iter_mut()
                .find(|group| group.sid == sid)
                .unwrap()
                .attributes = ENABLED;
            assert!(helper.verify(&enabled, (17, 0)).is_err(), "{sid}");
        }
        let local = policy();
        let mut without = valid(&local);
        without.groups.retain(|group| group.sid != NETWORK);
        assert!(local.verify(&without, (17, 0)).is_ok());
    }

    #[test]
    fn two_requesters_sharing_a_machine_never_share_account_sids() {
        let first = helper_policy(DOMAIN);
        let second = helper_policy("S-1-5-21-7-8-9-1106");
        assert_ne!(first.account, second.account);
        assert_ne!(first.account, policy().account);
    }

    #[test]
    fn helpers_must_be_local_shaped_and_requesters_real_users() {
        let logon = || logon_sid(1, 0);
        let account = Uuid::from_u128(1);
        for (requester, user) in [
            (DOMAIN, ENTRA),
            (DOMAIN, SYSTEM),
            (DOMAIN, "S-1-5-21-1-2-1009"),
            ("S-1-5-80-1-2-3-4-5", HELPER),
            ("S-1-5-21-1-2-3-04", HELPER),
            ("S-1-12-1-1-2-3", HELPER),
            ("", HELPER),
            (DOMAIN, ""),
        ] {
            assert!(
                RestrictedTokenPolicy::new(requester, user, account, logon()).is_err(),
                "{requester} as {user}"
            );
        }
        assert!(RestrictedTokenPolicy::new(ENTRA, HELPER, account, logon()).is_ok());
        assert!(RestrictedTokenPolicy::new(DOMAIN, HELPER, account, logon()).is_ok());
    }

    #[test]
    fn user_sids_are_local_domain_or_entra_accounts() {
        for sid in [LOCAL, DOMAIN, ENTRA, "S-1-5-21-4294967295-1-2-500"] {
            assert!(is_user_sid(sid), "{sid}");
        }
        for sid in [
            "S-1-5-18",
            "S-1-5-21-1-2-3",
            "S-1-5-21-1-2-3-4-5",
            "S-1-5-21-1-2-3-x",
            "S-1-5-21-1-2-3-01",
            "S-1-5-21-1-2-3-4294967296",
            "S-1-12-1-1-2-3",
            "S-1-12-2-1-2-3-4",
            "S-1-5-80-1-2-3-4",
            "S-1-5-21-1-2-3-4)(A;;GA;;;WD)",
        ] {
            assert!(!is_user_sid(sid), "{sid}");
        }
    }

    #[test]
    fn token_security_rejects_owner_bypass_and_extra_or_weaker_grants() {
        let policy = policy();
        let entries = [SYSTEM, &policy.logon].map(|sid| ObjectAce {
            sid: sid.to_owned(),
            mask: TOKEN_ALL_ACCESS,
            flags: 0,
        });
        assert!(policy.verify_token_security(SYSTEM, true, &entries).is_ok());
        assert!(
            policy
                .verify_token_security(&policy.user, true, &entries)
                .is_err()
        );
        assert!(
            policy
                .verify_token_security(SYSTEM, false, &entries)
                .is_err()
        );
        let mut extra = entries.to_vec();
        extra.push(ObjectAce {
            sid: policy.user.clone(),
            mask: 0x0004_0000,
            flags: 0,
        });
        assert!(policy.verify_token_security(SYSTEM, true, &extra).is_err());
        for change in [
            |ace: &mut ObjectAce| ace.sid = "S-1-1-0".to_owned(),
            |ace: &mut ObjectAce| ace.mask = 0x0004_0000,
            |ace: &mut ObjectAce| ace.flags = 0x10,
        ] {
            let mut changed = entries.clone();
            change(&mut changed[1]);
            assert!(
                policy
                    .verify_token_security(SYSTEM, true, &changed)
                    .is_err()
            );
        }
        let mut generic = entries;
        generic[0].mask = GENERIC_ALL;
        assert!(policy.verify_token_security(SYSTEM, true, &generic).is_ok());
    }

    #[test]
    fn publishing_a_process_never_grants_control_or_memory_access() {
        let policy = policy();
        let mut entries = [SYSTEM, &policy.logon]
            .map(|sid| ObjectAce {
                sid: sid.to_owned(),
                mask: PROCESS_ALL_ACCESS,
                flags: 0,
            })
            .to_vec();
        entries.push(ObjectAce {
            sid: policy.requester.clone(),
            mask: PROCESS_QUERY_LIMITED,
            flags: 0,
        });
        assert!(
            policy
                .verify_process_security(SYSTEM, true, &entries)
                .is_ok()
        );
        assert!(
            policy
                .verify_process_security(&policy.requester, true, &entries)
                .is_err()
        );
        let helper = helper_policy(DOMAIN);
        let mut granted = entries.clone();
        granted[0].sid = helper.logon.clone();
        granted[1].sid = SYSTEM.to_owned();
        granted[2].sid = HELPER.to_owned();
        assert!(
            helper
                .verify_process_security(SYSTEM, true, &granted)
                .is_err()
        );
        granted[2].sid = DOMAIN.to_owned();
        assert!(
            helper
                .verify_process_security(SYSTEM, true, &granted)
                .is_ok()
        );
        assert!(
            policy
                .verify_process_security(SYSTEM, false, &entries)
                .is_err()
        );
        for forbidden in [
            0x0001,
            0x0002,
            0x0008,
            0x0010,
            0x0020,
            0x0040,
            0x0004_0000,
            0x0008_0000,
        ] {
            let mut changed = entries.clone();
            changed[2].mask |= forbidden;
            assert!(
                policy
                    .verify_process_security(SYSTEM, true, &changed)
                    .is_err()
            );
        }
        assert!(
            policy
                .verify_token_security(SYSTEM, true, &entries)
                .is_err()
        );
    }

    #[test]
    fn only_exact_full_token_policy_passes() {
        let policy = policy();
        assert!(policy.verify(&valid(&policy), (17, 0)).is_ok());
        let token = valid(&policy);
        assert!(policy.verify(&token, (18, 0)).is_err());
        for change in [
            |token: &mut TokenSnapshot| token.user = "S-1-5-18".to_owned(),
            |token: &mut TokenSnapshot| token.user_attributes = ENABLED,
            |token: &mut TokenSnapshot| token.session = 1,
            |token: &mut TokenSnapshot| token.kind = 2,
            |token: &mut TokenSnapshot| token.app_container = 1,
            |token: &mut TokenSnapshot| token.integrity = "S-1-16-8192".to_owned(),
        ] {
            let mut token = valid(&policy);
            change(&mut token);
            assert!(policy.verify(&token, (17, 0)).is_err());
        }
    }

    #[test]
    fn enabled_extra_groups_missing_restrictors_and_privileges_are_rejected() {
        let policy = policy();
        let mut token = valid(&policy);
        token.groups.push(TokenGroup {
            sid: "S-1-5-4".to_owned(),
            attributes: ENABLED,
        });
        assert!(policy.verify(&token, (17, 0)).is_err());
        let mut token = valid(&policy);
        token.restricting.pop();
        assert!(policy.verify(&token, (17, 0)).is_err());
        let mut token = valid(&policy);
        token.restricting[0] = token.restricting[1].clone();
        assert!(policy.verify(&token, (17, 0)).is_err());
        let mut token = valid(&policy);
        token.privileges.push("SeImpersonatePrivilege".to_owned());
        assert!(policy.verify(&token, (17, 0)).is_err());
    }

    #[test]
    fn broad_groups_are_explicit_and_logon_membership_cannot_be_forged() {
        let policy = policy();
        for sid in [USERS, EVERYONE, AUTHENTICATED_USERS, &policy.logon] {
            let mut token = valid(&policy);
            token
                .groups
                .iter_mut()
                .find(|group| group.sid == sid)
                .unwrap()
                .attributes = DENY_ONLY;
            assert!(policy.verify(&token, (17, 0)).is_err());
        }
        let mut token = valid(&policy);
        token
            .groups
            .iter_mut()
            .find(|group| group.sid == policy.logon)
            .unwrap()
            .attributes = ENABLED;
        assert!(policy.verify(&token, (17, 0)).is_err());
    }

    #[test]
    fn group_restriction_preserves_only_known_members_and_the_integrity_label() {
        let policy = policy();
        for sid in policy.allowed() {
            assert!(!policy.disables(&TokenGroup {
                sid: sid.to_owned(),
                attributes: ENABLED
            }));
        }
        for sid in [&policy.user, "S-1-5-32-544", "S-1-15-2-1"] {
            assert!(policy.disables(&TokenGroup {
                sid: sid.to_owned(),
                attributes: ENABLED
            }));
        }
        assert!(!policy.disables(&TokenGroup {
            sid: "S-1-16-12288".to_owned(),
            attributes: INTEGRITY
        }));
    }

    #[test]
    fn invalid_accounts_and_logon_identifiers_fail_closed() {
        let refused = |user: &str, account, logon| {
            RestrictedTokenPolicy::new(user, user, account, logon).is_err()
        };
        for logon in ["S-1-5-5-1-2-3", "S-1-5-5-01-2", "S-1-5-5-x-2", "S-1-5-18"] {
            assert!(refused("S-1-5-21-1", Uuid::from_u128(1), logon.to_owned()));
        }
        assert!(refused("S-1-5-18", Uuid::from_u128(1), logon_sid(1, 0)));
        assert!(refused("S-1-5-21-1", Uuid::nil(), logon_sid(1, 0)));
    }
}
