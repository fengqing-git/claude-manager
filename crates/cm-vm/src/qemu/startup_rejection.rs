use crate::VmError;

/// The `reason` of each helper account code, which the app turns into what IT has to allow.
const WINDOWS_HELPER_ACCOUNT: &str = "windows_helper_account";
const WINDOWS_HELPER_CONFLICT: &str = "windows_helper_conflict";
const WINDOWS_HELPER_LOGON: &str = "windows_helper_logon";
/// The folder an account's disk was moved to no longer keeps others out, or isn't that folder.
const WINDOWS_DISK_LOCATION_REFUSED: &str = "windows_disk_location_refused";
/// Windows lets this program read no drive letter, as when another program opened it with lowered
/// rights. The disk itself is not at fault.
const WINDOWS_DRIVES_HIDDEN: &str = "windows_drives_hidden";
/// The path of the account's disk, or of the installed app, has characters that this computer's
/// language for non-Unicode programs lacks.
const WINDOWS_DISK_PATH_CHARACTERS: &str = "windows_disk_path_characters";
const WINDOWS_INSTALL_PATH_CHARACTERS: &str = "windows_install_path_characters";

pub(super) fn failure(code: &str) -> VmError {
    let (stage, reason) = match code {
        "linux_configuration" => ("Linux configuration", None),
        "linux_account_lease" => ("Linux account lease", None),
        "linux_client" => ("Linux client verification", None),
        "linux_identity" => ("Linux identity preparation", None),
        "linux_logon" => ("Linux isolated logon", None),
        "linux_token" => ("Linux security token verification", None),
        "linux_storage" => ("Linux storage preparation", None),
        "linux_storage_location" => ("Linux disk location", Some(WINDOWS_DISK_LOCATION_REFUSED)),
        "linux_storage_drives" => ("Linux disk drive lookup", Some(WINDOWS_DRIVES_HIDDEN)),
        "linux_storage_characters" => (
            "Linux disk path characters",
            Some(WINDOWS_DISK_PATH_CHARACTERS),
        ),
        "linux_install_characters" => (
            "Linux firmware path characters",
            Some(WINDOWS_INSTALL_PATH_CHARACTERS),
        ),
        "linux_network_policy" => ("Linux network policy verification", None),
        "linux_assets" => ("Linux runtime asset verification", None),
        "linux_desktop" => ("Linux private desktop creation", None),
        "linux_process" => ("Linux isolated process creation", None),
        "linux_helper_account" => (
            "Linux helper account preparation",
            Some(WINDOWS_HELPER_ACCOUNT),
        ),
        "linux_helper_conflict" => (
            "Linux helper account conflict",
            Some(WINDOWS_HELPER_CONFLICT),
        ),
        "linux_helper_logon" => ("Linux helper account sign-in", Some(WINDOWS_HELPER_LOGON)),
        "linux_helper_domain_controller" => ("Linux helper account on a domain controller", None),
        _ => ("Linux startup", None),
    };
    VmError::RuntimeRejected { stage, reason }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_stage_codes_preserve_useful_startup_details() {
        for (code, stage, reason) in [
            ("linux_configuration", "Linux configuration", None),
            ("linux_account_lease", "Linux account lease", None),
            ("linux_client", "Linux client verification", None),
            ("linux_identity", "Linux identity preparation", None),
            ("linux_logon", "Linux isolated logon", None),
            ("linux_token", "Linux security token verification", None),
            ("linux_storage", "Linux storage preparation", None),
            (
                "linux_storage_location",
                "Linux disk location",
                Some(WINDOWS_DISK_LOCATION_REFUSED),
            ),
            (
                "linux_storage_drives",
                "Linux disk drive lookup",
                Some(WINDOWS_DRIVES_HIDDEN),
            ),
            (
                "linux_storage_characters",
                "Linux disk path characters",
                Some(WINDOWS_DISK_PATH_CHARACTERS),
            ),
            (
                "linux_install_characters",
                "Linux firmware path characters",
                Some(WINDOWS_INSTALL_PATH_CHARACTERS),
            ),
            (
                "linux_network_policy",
                "Linux network policy verification",
                None,
            ),
            ("linux_assets", "Linux runtime asset verification", None),
            ("linux_desktop", "Linux private desktop creation", None),
            ("linux_process", "Linux isolated process creation", None),
            (
                "linux_helper_account",
                "Linux helper account preparation",
                Some(WINDOWS_HELPER_ACCOUNT),
            ),
            (
                "linux_helper_conflict",
                "Linux helper account conflict",
                Some(WINDOWS_HELPER_CONFLICT),
            ),
            (
                "linux_helper_domain_controller",
                "Linux helper account on a domain controller",
                None,
            ),
            (
                "linux_helper_logon",
                "Linux helper account sign-in",
                Some(WINDOWS_HELPER_LOGON),
            ),
            ("linux_startup", "Linux startup", None),
        ] {
            let error = failure(code);
            assert_eq!(
                error.to_string(),
                format!("the VM failed to start: runtime service rejected {stage}")
            );
            assert_eq!(error.reason(), reason, "{code}");
        }
    }

    #[test]
    fn unknown_codes_cannot_inject_private_data_into_error_details() {
        for code in ["", "private D:\\user\\file", "S-1-5-18\nWindows error 5"] {
            let error = failure(code);
            assert_eq!(
                error.to_string(),
                "the VM failed to start: runtime service rejected Linux startup"
            );
            assert_eq!(error.reason(), None);
        }
    }
}
