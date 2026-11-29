use super::super::super::runtime_cdp::Cdp;
use super::super::Result;
use super::super::protocol::{Config, ensure};
use super::assets::Assets;
use cm_model::InstanceId;
use cm_platform::ProcessIdentity;
use cm_platform::browser_process::observe_browser_sandbox;
use serde_json::{Value, json};
use std::path::Path;

fn verified_flags(command: &str, executable: &Path, profile: &Path) -> Result<()> {
    ensure(
        command.len() <= 65536 && !command.contains('\0'),
        "bounded native command line required",
    )?;
    let executable = executable
        .to_str()
        .ok_or("native executable is not UTF-8")?;
    let profile = profile.to_str().ok_or("private profile is not UTF-8")?;
    ensure(
        !profile.chars().any(char::is_whitespace),
        "diagnostic profile must have unambiguous native arguments",
    )?;
    let arguments = command
        .strip_prefix(executable)
        .and_then(|value| value.strip_prefix(' '))
        .ok_or("native command executable differs from its process identity")?;
    let arguments: Vec<_> = arguments.split_ascii_whitespace().collect();
    let has = |name: &str| arguments.contains(&name);
    ensure(
        has("--use-fake-device-for-media-stream")
            && has("--remote-debugging-pipe")
            && has(&format!("--user-data-dir={profile}"))
            && !arguments
                .iter()
                .any(|value| *value == "--no-sandbox" || value.starts_with("--no-sandbox=")),
        "native fake-device, sandbox, pipe, or account-profile flags were not verified",
    )
}

pub(super) async fn native(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    assets: &Assets,
    policies: &Value,
) -> Result<Value> {
    let value = cdp.call("SystemInfo.getInfo", json!({}), None).await?;
    let processes = cdp
        .call("SystemInfo.getProcessInfo", json!({}), None)
        .await?;
    let rows = processes["processInfo"]
        .as_array()
        .filter(|rows| rows.len() <= 64)
        .ok_or("bounded native process information required")?;
    let browsers: Vec<_> = rows.iter().filter(|row| row["type"] == "browser").collect();
    ensure(
        browsers.len() == 1,
        "exactly one private browser main process is required",
    )?;
    let pid = browsers[0]["id"]
        .as_u64()
        .and_then(|pid| u32::try_from(pid).ok())
        .ok_or("invalid native browser process")?;
    let identity = ProcessIdentity::of(pid)?.ok_or("native browser process exited")?;
    let executable = config
        .bundle
        .join("Chromium.app/Contents/MacOS/Chromium")
        .canonicalize()?;
    let profile = config
        .output
        .join(account.to_string())
        .join("browser")
        .canonicalize()?;
    ensure(
        identity.executable == executable
            && policies["processes"].as_array().is_some_and(|rows| {
                rows.iter().any(|row| {
                    row["pid"] == pid
                        && row["role"] == "browser"
                        && row["policy"]["sandboxed"] == true
                        && row["policy"]["unfiltered_network_outbound_denied"] == true
                })
            }),
        "private native browser identity or validated sandbox differs",
    )?;
    verified_flags(
        value["commandLine"]
            .as_str()
            .ok_or("native command line unavailable")?,
        &executable,
        &profile,
    )?;
    ensure(
        ProcessIdentity::of(pid)?.is_some_and(|current| current.is_same_process(&identity)),
        "native browser identity changed during attestation",
    )?;
    Ok(
        json!({"version":1,"diagnosticNative":true,"fakeMedia":true,"sandboxValidated":true,
        "browserIdentity":identity,"privateSampleSha256":assets.sample_sha256,"profile":profile,
        "profileVerified":true,"nativeFlags":{"fakeDevice":true,"noSandboxAbsent":true,"remoteDebuggingPipe":true}}),
    )
}

pub(super) async fn renderers(
    cdp: &mut Cdp,
    config: &Config,
    account: InstanceId,
    phase: u8,
) -> Result<Value> {
    let observed = super::super::checks::sandbox(cdp, config).await?;
    config.observe(account, phase, "sandbox", &observed).await?;
    super::super::checks::validate_sandbox(&observed)?;
    let rows = observed["processes"]
        .as_array()
        .filter(|rows| rows.len() <= 64)
        .ok_or("bounded native renderer process information required")?;
    let prefix = config
        .bundle
        .join("Chromium.app/Contents/Frameworks")
        .canonicalize()?;
    let mut result = Vec::new();
    for row in rows.iter().filter(|row| row["type"] == "renderer") {
        let pid = row["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok())
            .ok_or("invalid renderer PID")?;
        let identity =
            ProcessIdentity::of(pid)?.ok_or("native renderer exited during OOP verification")?;
        ensure(
            identity.executable.starts_with(&prefix)
                && identity
                    .executable
                    .file_name()
                    .is_some_and(|name| name == "Chromium Helper (Renderer)"),
            "OOP renderer executable differs from the signed private bundle",
        )?;
        let policy = observe_browser_sandbox(pid, &config.canary)?;
        ensure(
            policy.sandboxed
                && policy.unfiltered_network_outbound_denied
                && policy.unrelated_file_write_denied,
            "OOP renderer lost its original file or outbound sandbox",
        )?;
        ensure(
            ProcessIdentity::of(pid)?.is_some_and(|current| current.is_same_process(&identity)),
            "native renderer identity changed during OOP verification",
        )?;
        result.push(json!({"identity":identity,"sandboxed":true,"outboundDenied":true,"fileWriteDenied":true}));
    }
    ensure(
        result.len() >= 2,
        "separate main and OOP native renderer processes were not observed",
    )?;
    Ok(json!(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_flag_attestation_requires_real_switch_tokens_and_account_profile() {
        let executable = Path::new("/private/core/Chromium");
        let profile = Path::new("/private/output/account/browser");
        let good = "/private/core/Chromium --user-data-dir=/private/output/account/browser --remote-debugging-pipe --use-fake-device-for-media-stream";
        assert!(verified_flags(good, executable, profile).is_ok());
        for command in [
            good.replace(
                "--use-fake-device-for-media-stream",
                "--url=--use-fake-device-for-media-stream",
            ),
            good.replace("account/browser", "other/browser"),
            format!("{good} --no-sandbox"),
            format!("{good} --no-sandbox=0"),
        ] {
            assert!(verified_flags(&command, executable, profile).is_err());
        }
    }
}
