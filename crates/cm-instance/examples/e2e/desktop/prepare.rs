//! Puts the freshly built display program and the session launcher where the daemon would.

use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use anyhow::{Context, bail};
use cm_instance::{ExitStatus, InstanceRuntime};

use crate::env::Env;
use crate::guest;
use crate::sharing::project;

const PORTAL: &str = "claudemanager.portal";
const PORTALS_CONF: &str = "claudemanager-portals.conf";

/// The display program built with
/// `cargo zigbuild --release --target aarch64-unknown-linux-musl -p cm-desktop-display`;
/// `E2E_DESKTOP_DISPLAY` overrides.
fn display_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("E2E_DESKTOP_DISPLAY") {
        return PathBuf::from(path);
    }
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target"));
    target.join("aarch64-unknown-linux-musl/release/cm-desktop-display")
}

/// Installs both programs to `/usr/local/libexec/cm/` and the file chooser portal's files to
/// `/usr/share/xdg-desktop-portal/`, as the install script does; returns Claude Desktop's
/// version.
pub async fn install(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<String> {
    let binary = display_binary();
    if !binary.is_file() {
        bail!(
            "{} is missing; build it with cargo zigbuild",
            binary.display()
        );
    }
    // `E2E_DESKTOP_LAUNCHER` tries a changed launcher without touching the shipped one.
    let launcher = std::env::var_os("E2E_DESKTOP_LAUNCHER")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/desktop/cm-desktop-session")
        });
    let folder = env.path("desktop/bin");
    std::fs::create_dir_all(&folder)?;
    let sources = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/desktop");
    for (from, name) in [
        (binary, "cm-desktop-display"),
        (launcher, "cm-desktop-session"),
        (sources.join(PORTAL), PORTAL),
        (sources.join(PORTALS_CONF), PORTALS_CONF),
    ] {
        let to = folder.join(name);
        std::fs::copy(&from, &to).with_context(|| format!("copying {}", from.display()))?;
        std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))?;
    }
    // A writable shared folder too, for pasting and dropping files that are already in Linux.
    let files = env.path("desktop/files");
    std::fs::create_dir_all(&files)?;
    std::fs::write(files.join("shared.txt"), "a file in a shared folder\n")?;
    runtime
        .set_projects(vec![project(&folder, true)?, project(&files, false)?])
        .await?;
    let quoted = cm_guest::quote(folder.canonicalize()?.to_str().unwrap_or_default());
    let ran = guest::root(
        runtime,
        &format!(
            "install -d -m 0755 /usr/local/libexec/cm /usr/share/xdg-desktop-portal/portals && install -m 0755 {quoted}/cm-desktop-display {quoted}/cm-desktop-session /usr/local/libexec/cm/ && install -m 0644 {quoted}/{PORTAL} /usr/share/xdg-desktop-portal/portals/ && install -m 0644 {quoted}/{PORTALS_CONF} /usr/share/xdg-desktop-portal/"
        ),
    )
    .await?;
    if ran.status != ExitStatus::Code(0) {
        bail!(
            "installing the display program failed: {}",
            ran.stderr.trim()
        );
    }
    let version = guest::sh(runtime, "dpkg-query -W -f='${Version}' claude-desktop").await?;
    if version.status != ExitStatus::Code(0) {
        bail!(
            "Claude Desktop is not installed in this VM; run desktop-sh with the install script first"
        );
    }
    Ok(version.stdout.trim().to_owned())
}

/// The keyring password of this test account, kept between runs so its keyring opens again.
pub fn keyring_secret(env: &Env) -> anyhow::Result<String> {
    let path = env.path("desktop/keyring-secret");
    if let Ok(secret) = std::fs::read_to_string(&path)
        && secret.trim().len() == 64
    {
        return Ok(secret.trim().to_owned());
    }
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    let secret: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    std::fs::create_dir_all(env.path("desktop"))?;
    std::fs::write(&path, &secret)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    Ok(secret)
}
