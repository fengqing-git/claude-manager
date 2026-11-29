//! QEMU must be signed and carry exactly one entitlement. Pure, like [`super::checks`].

use std::path::{Path, PathBuf};

use cm_platform::{CodeSignature, SignatureError};
use cm_proto::{Check, CheckId, CheckOutcome, CheckStatus};

use crate::shortcuts::tilde;

const VIRTUALIZATION_ENTITLEMENT: &str = "com.apple.security.hypervisor";

/// The program that runs guests must be signed and carry exactly the hypervisor entitlement.
pub(super) fn vm_helper(
    qemu: Option<(PathBuf, Result<CodeSignature, SignatureError>)>,
    home: &Path,
) -> Check {
    let check = |status, outcome| Check::new(CheckId::VmHelper, status, outcome);
    let Some((path, signature)) = qemu else {
        return check(CheckStatus::Error, CheckOutcome::Missing);
    };
    let shown = tilde(&path, home);
    let signature = match signature {
        Ok(signature) => signature,
        Err(SignatureError::NotSigned(_)) => {
            return check(CheckStatus::Error, CheckOutcome::Unsigned).with_param("path", shown);
        }
        Err(SignatureError::Unreadable(_) | SignatureError::Run(_)) => {
            return check(CheckStatus::Warning, CheckOutcome::Unknown).with_param("path", shown);
        }
    };
    let is_exact = signature.entitlements.len() == 1
        && signature.entitlements.get(VIRTUALIZATION_ENTITLEMENT) == Some(&Some(true));
    if !is_exact {
        let entitlements: Vec<&str> = signature.entitlements.keys().map(String::as_str).collect();
        let listed = if entitlements.is_empty() {
            "—".to_owned()
        } else {
            entitlements.join(", ")
        };
        return check(CheckStatus::Error, CheckOutcome::WrongEntitlements)
            .with_param("path", shown)
            .with_param("entitlements", listed);
    }
    check(CheckStatus::Ok, CheckOutcome::Ok).with_param("path", shown)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cm_platform::CommandError;

    use super::*;

    const HOME: &str = "/Users/a";

    fn outcome(check: &Check) -> (CheckStatus, CheckOutcome) {
        assert!(
            check.id.outcomes().contains(&check.outcome),
            "{} can't be {}",
            check.id,
            check.outcome
        );
        (check.status, check.outcome)
    }

    #[test]
    fn qemu_needs_a_signature_and_one_entitlement() {
        let home = Path::new(HOME);
        let path = PathBuf::from("/Applications/Claude Manager.app/Contents/Helpers/cm-vmhelper");
        let signed = |is_adhoc, entitlements: &[(&str, Option<bool>)]| {
            Some((
                path.clone(),
                Ok(CodeSignature {
                    is_adhoc,
                    entitlements: entitlements
                        .iter()
                        .map(|(key, value)| ((*key).to_owned(), *value))
                        .collect::<BTreeMap<_, _>>(),
                }),
            ))
        };
        let exact = [(VIRTUALIZATION_ENTITLEMENT, Some(true))];
        assert_eq!(
            outcome(&vm_helper(signed(true, &exact), home)).0,
            CheckStatus::Ok
        );
        // Releases are signed with a named certificate, builds without one ad hoc.
        assert_eq!(
            outcome(&vm_helper(signed(false, &exact), home)),
            (CheckStatus::Ok, CheckOutcome::Ok)
        );
        let extra = [
            (VIRTUALIZATION_ENTITLEMENT, Some(true)),
            ("com.apple.security.network.client", Some(true)),
        ];
        let check = vm_helper(signed(false, &extra), home);
        assert_eq!(
            outcome(&check),
            (CheckStatus::Error, CheckOutcome::WrongEntitlements)
        );
        assert!(check.params["entitlements"].contains("network.client"));
        let off = [(VIRTUALIZATION_ENTITLEMENT, Some(false))];
        assert_eq!(
            outcome(&vm_helper(signed(true, &off), home)).1,
            CheckOutcome::WrongEntitlements
        );
        assert_eq!(
            outcome(&vm_helper(signed(true, &[]), home)).1,
            CheckOutcome::WrongEntitlements
        );
        assert_eq!(
            outcome(&vm_helper(None, home)),
            (CheckStatus::Error, CheckOutcome::Missing)
        );
        let unsigned = Some((path.clone(), Err(SignatureError::NotSigned(path.clone()))));
        assert_eq!(
            outcome(&vm_helper(unsigned, home)).1,
            CheckOutcome::Unsigned
        );
        let timed_out = Some((
            path.clone(),
            Err(SignatureError::Run(CommandError::TimedOut {
                program: "/usr/bin/codesign".into(),
                timeout: std::time::Duration::from_secs(10),
            })),
        ));
        assert_eq!(
            outcome(&vm_helper(timed_out, home)).1,
            CheckOutcome::Unknown
        );
    }
}
