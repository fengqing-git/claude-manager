use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};

use super::bundle::Bundle;
use super::wire::{Request, invalid};
use crate::browser::memory_guard::Role;
use crate::browser::regional::BrowserRegional;

pub(super) struct Prepared {
    pub(super) role: Role,
    pub(super) program: PathBuf,
    pub(super) arguments: Vec<OsString>,
    pub(super) environment: Vec<(OsString, OsString)>,
    pub(super) descriptors: Vec<(OwnedFd, i32)>,
    pub(super) directory: PathBuf,
    pub(super) new_process_group: bool,
    pub(super) disclaim: bool,
    pub(super) mitigations: bool,
}

impl Prepared {
    pub(super) fn new(
        request: Request,
        descriptors: Vec<OwnedFd>,
        bundle: &Bundle,
        profile: &Path,
        parent: u32,
        regional: &BrowserRegional,
    ) -> io::Result<Self> {
        if request.op != "spawn"
            || request.pid.is_some()
            || request.token.is_some()
            || request.signal.is_some()
        {
            return Err(io::Error::other("invalid browser helper request envelope"));
        }
        let mut argv = request.argv.ok_or_else(invalid)?;
        let environment = request.env.ok_or_else(invalid)?;
        let map = request.fd_map.ok_or_else(invalid)?;
        let cwd = request.cwd.ok_or_else(invalid)?;
        if argv.len() < 2
            || argv.len() > 256
            || argv
                .iter()
                .any(|arg| arg.contains('\0') || arg.len() > 16384)
            || argv.iter().map(String::len).sum::<usize>() > 49152
            || map.len() != descriptors.len()
            || map.len() > 64
            || ![0, 1, 2].iter().all(|target| map.contains(target))
            || map.iter().any(|target| !(0..=16384).contains(target))
            || map.iter().collect::<BTreeSet<_>>().len() != map.len()
        {
            return Err(io::Error::other(
                "invalid browser helper argument or descriptor map",
            ));
        }
        strip_main_diagnostics(&mut argv, bundle.diagnostic);
        let mut switches = BTreeMap::new();
        for argument in &argv[1..] {
            let text = argument.strip_prefix("--").ok_or_else(|| {
                io::Error::other("browser helper arguments must use named switches")
            })?;
            let (name, value) = text.split_once('=').unwrap_or((text, ""));
            if name.is_empty() || switches.insert(name, value).is_some() || forbidden(name) {
                return Err(io::Error::other(format!(
                    "duplicate or forbidden browser helper switch {name:?}"
                )));
            }
        }
        let role = switches.get("type").copied().ok_or_else(invalid)?;
        require_native_sandbox(role, &switches, &map)?;
        require_regional_settings(role, &switches, regional)?;
        let program = bundle.helper(
            Path::new(&argv[0]),
            role,
            switches.get("service-sandbox-type").copied(),
        )?;
        if let Some(value) = switches.get("user-data-dir")
            && Path::new(value) != profile
        {
            return Err(io::Error::other(
                "browser helper profile differs from its account",
            ));
        }
        if !cwd.is_empty() && Path::new(&cwd) != profile {
            return Err(io::Error::other(
                "browser helper working directory differs from its account",
            ));
        }
        let environment = environment_for(environment, profile, parent)?;
        Ok(Self {
            role: Role::of_helper(role),
            program,
            arguments: argv.into_iter().skip(1).map(OsString::from).collect(),
            environment,
            descriptors: descriptors.into_iter().zip(map).collect(),
            directory: profile.to_path_buf(),
            new_process_group: request.new_process_group.ok_or_else(invalid)?,
            disclaim: request.disclaim_responsibility.ok_or_else(invalid)?,
            mitigations: request.cpu_mitigations.ok_or_else(invalid)?,
        })
    }
}

fn require_regional_settings(
    role: &str,
    switches: &BTreeMap<&str, &str>,
    regional: &BrowserRegional,
) -> io::Result<()> {
    if switches.get("lang").copied() != Some(regional.language.as_str())
        || switches
            .get("accept-lang")
            .is_some_and(|value| *value != regional.language)
        || (role == "renderer"
            && switches.get("cm-browser-timezone").copied() != Some(regional.timezone.as_str()))
        || (role != "renderer" && switches.contains_key("cm-browser-timezone"))
    {
        return Err(io::Error::other(
            "browser helper regional settings differ from its account",
        ));
    }
    Ok(())
}

fn strip_main_diagnostics(arguments: &mut Vec<String>, diagnostic: bool) {
    if diagnostic {
        let mut index = 0;
        arguments.retain(|value| {
            let keep = index == 0 || value != "--remote-debugging-pipe";
            index += 1;
            keep
        });
    }
}

fn require_native_sandbox(
    role: &str,
    switches: &BTreeMap<&str, &str>,
    descriptors: &[i32],
) -> io::Result<()> {
    if let Some(value) = switches.get("seatbelt-client") {
        let fd = value.parse::<i32>().map_err(io::Error::other)?;
        if fd < 3 || fd.to_string() != *value || !descriptors.contains(&fd) {
            return Err(invalid());
        }
        return Ok(());
    }
    if role == "utility" && switches.get("service-sandbox-type") == Some(&"none") {
        return Ok(());
    }
    Err(invalid())
}

fn forbidden(name: &str) -> bool {
    matches!(
        name,
        "no-sandbox"
            | "disable-sandbox"
            | "disable-gpu-sandbox"
            | "disable-web-security"
            | "single-process"
            | "in-process-gpu"
            | "renderer-cmd-prefix"
            | "utility-cmd-prefix"
            | "gpu-launcher"
            | "browser-subprocess-path"
            | "cm-browser-control-handle"
            | "cm-browser-network-handle"
            | "cm-browser-spawn-handle"
            | "cm-browser-account-geolocation"
            | "remote-debugging-port"
            | "remote-debugging-pipe"
            | "remote-debugging-address"
    )
}

fn environment_for(
    entries: Vec<String>,
    profile: &Path,
    parent: u32,
) -> io::Result<Vec<(OsString, OsString)>> {
    if entries.len() > 64 || entries.iter().map(String::len).sum::<usize>() > 16384 {
        return Err(invalid());
    }
    let user_home = cm_platform::user_home_dir()?;
    let mut values = BTreeMap::new();
    for entry in entries {
        let (key, value) = entry.split_once('=').ok_or_else(invalid)?;
        if value.contains('\0') || values.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(invalid());
        }
        match key {
            "HOME" if Path::new(value) == profile || Path::new(value) == user_home => {}
            "TMPDIR" if Path::new(value) == profile.join("tmp") => {}
            "PATH" if value == "/usr/bin:/bin" => {}
            "LANG" | "LC_CTYPE" if value == "en_US.UTF-8" => {}
            "MallocNanoZone" if value == "0" => {}
            "OS_ACTIVITY_MODE" if value == "disable" => {}
            "MACH_PORT_RENDEZVOUS_PEER_VALDATION" if matches!(value, "1" | "2") => {}
            "CM_CHROMIUM_PARENT_PID" if value.parse::<u32>().ok() == Some(parent) => {}
            _ => {
                return Err(io::Error::other(format!(
                    "browser helper environment key or value is not allowed: {key:?}"
                )));
            }
        }
    }
    values.insert("HOME".into(), profile.to_string_lossy().into_owned());
    values.insert(
        "TMPDIR".into(),
        profile.join("tmp").to_string_lossy().into_owned(),
    );
    values.insert("PATH".into(), "/usr/bin:/bin".into());
    values.insert("LANG".into(), "en_US.UTF-8".into());
    values.insert("CM_CHROMIUM_PARENT_PID".into(), parent.to_string());
    Ok(values
        .into_iter()
        .map(|(name, value)| (name.into(), value.into()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_regional_settings_cannot_inherit_the_host_or_choose_another_account() {
        let regional = BrowserRegional {
            language: "zh-TW".into(),
            timezone: "Asia/Taipei".into(),
        };
        let renderer = BTreeMap::from([("lang", "zh-TW"), ("cm-browser-timezone", "Asia/Taipei")]);
        assert!(require_regional_settings("renderer", &renderer, &regional).is_ok());
        assert!(
            require_regional_settings("utility", &BTreeMap::from([("lang", "zh-TW")]), &regional)
                .is_ok()
        );
        for bad in [
            BTreeMap::new(),
            BTreeMap::from([("lang", "en-US"), ("cm-browser-timezone", "Asia/Taipei")]),
            BTreeMap::from([
                ("lang", "zh-TW"),
                ("cm-browser-timezone", "America/Chicago"),
            ]),
            BTreeMap::from([
                ("lang", "zh-TW"),
                ("cm-browser-timezone", "Asia/Taipei"),
                ("accept-lang", "en-US"),
            ]),
        ] {
            assert!(require_regional_settings("renderer", &bad, &regional).is_err());
        }
        assert!(require_regional_settings("gpu-process", &renderer, &regional).is_err());
    }

    #[test]
    fn diagnostic_pipe_is_never_forwarded_to_a_helper() {
        let original = vec![
            "helper".to_owned(),
            "--type=renderer".to_owned(),
            "--remote-debugging-pipe".to_owned(),
            "--remote-debugging-pipe=unexpected".to_owned(),
        ];
        let mut diagnostic = original.clone();
        strip_main_diagnostics(&mut diagnostic, true);
        assert_eq!(diagnostic.len(), 3);
        assert!(
            !diagnostic
                .iter()
                .any(|value| value == "--remote-debugging-pipe")
        );
        assert!(
            diagnostic
                .iter()
                .any(|value| value == "--remote-debugging-pipe=unexpected")
        );
        let mut production = original.clone();
        strip_main_diagnostics(&mut production, false);
        assert_eq!(production, original);
        assert!(forbidden("remote-debugging-pipe"));
        assert!(forbidden("cm-browser-account-geolocation"));
    }

    #[test]
    fn rejects_dynamic_loader_injection_and_foreign_profiles() {
        let profile = Path::new("/private/account/browser");
        for entry in [
            "DYLD_INSERT_LIBRARIES=/tmp/x",
            "HOME=/tmp/other",
            "PATH=/tmp",
            "CM_CHROMIUM_PARENT_PID=999",
            "LD_PRELOAD=/tmp/x",
        ] {
            assert!(environment_for(vec![entry.into()], profile, 123).is_err());
        }
        let environment = environment_for(vec![], profile, 123).unwrap();
        assert!(environment.contains(&("CM_CHROMIUM_PARENT_PID".into(), "123".into())));
    }

    #[test]
    fn accepts_trusted_parent_home_but_keeps_helpers_in_the_account_home() {
        let profile = Path::new("/private/account/browser");
        let user_home = cm_platform::user_home_dir().unwrap();
        for supplied in [user_home.as_path(), profile] {
            let environment =
                environment_for(vec![format!("HOME={}", supplied.display())], profile, 123)
                    .unwrap();
            assert!(environment.contains(&("HOME".into(), profile.as_os_str().to_os_string())));
            assert!(environment.contains(&("TMPDIR".into(), profile.join("tmp").into_os_string())));
        }
        for forged in [
            user_home.join("untrusted"),
            profile.join(".."),
            PathBuf::from("relative-home"),
        ] {
            assert!(
                environment_for(vec![format!("HOME={}", forged.display())], profile, 123).is_err()
            );
        }
    }

    #[test]
    fn rejects_sandbox_bypass_and_foreign_control_handles() {
        for name in [
            "no-sandbox",
            "disable-gpu-sandbox",
            "renderer-cmd-prefix",
            "cm-browser-spawn-handle",
            "remote-debugging-port",
        ] {
            assert!(forbidden(name));
        }
        assert!(!forbidden("seatbelt-client"));
    }

    #[test]
    fn only_originally_unsandboxed_utility_can_omit_the_native_policy() {
        let empty = BTreeMap::new();
        for role in ["renderer", "gpu-process", "utility"] {
            assert!(require_native_sandbox(role, &empty, &[0, 1, 2]).is_err());
        }
        let unsandboxed = BTreeMap::from([("service-sandbox-type", "none")]);
        assert!(require_native_sandbox("utility", &unsandboxed, &[0, 1, 2]).is_ok());
        assert!(require_native_sandbox("renderer", &unsandboxed, &[0, 1, 2]).is_err());
        let native = BTreeMap::from([("seatbelt-client", "8")]);
        assert!(require_native_sandbox("renderer", &native, &[0, 1, 2, 8]).is_ok());
        assert!(require_native_sandbox("renderer", &native, &[0, 1, 2]).is_err());
        for value in ["0", "08", "-1", "16385"] {
            assert!(
                require_native_sandbox(
                    "gpu-process",
                    &BTreeMap::from([("seatbelt-client", value)]),
                    &[0, 1, 2, 8]
                )
                .is_err()
            );
        }
    }
}
