//! `user-data`: `#cloud-config` followed by JSON, which is also valid YAML.
//!
//! The serial bridge installs its pinned offline dependencies before SSH starts;
//! application provisioning happens later over SSH.

use serde::Serialize;
use zeroize::Zeroizing;

use super::{SeedConfig, SeedError};

/// Large enough that serialising never reallocates, so no stray copies of the key are left behind.
const OUTPUT_CAPACITY: usize = 64 * 1024;

#[derive(Serialize)]
struct UserData<'a> {
    hostname: String,
    manage_etc_hosts: bool,
    /// Always `false`: cloud-init skips its locale module (see `render`).
    locale: bool,
    timezone: &'a str,
    users: [User<'a>; 1],
    disable_root: bool,
    ssh_pwauth: bool,
    ssh_deletekeys: bool,
    ssh_genkeytypes: [&'static str; 1],
    ssh_keys: HostKeys<'a>,
    bootcmd: Vec<Vec<String>>,
    write_files: Vec<WriteFile>,
    runcmd: Vec<Vec<String>>,
    growpart: GrowPart,
    resize_rootfs: bool,
    package_update: bool,
    package_upgrade: bool,
}

#[derive(Serialize)]
struct User<'a> {
    name: &'a str,
    uid: u32,
    homedir: &'a str,
    shell: &'static str,
    lock_passwd: bool,
    sudo: &'static str,
    ssh_authorized_keys: [&'a str; 1],
}

#[derive(Serialize)]
struct HostKeys<'a> {
    ed25519_private: &'a str,
    ed25519_public: &'a str,
}

#[derive(Serialize)]
struct WriteFile {
    path: &'static str,
    content: String,
    owner: &'static str,
    permissions: &'static str,
}

#[derive(Serialize)]
struct GrowPart {
    mode: &'static str,
    devices: [&'static str; 1],
}

/// How a seed installs the serial management bridge.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BridgeStyle {
    #[cfg(windows)]
    Windows,
    #[cfg(not(windows))]
    Mac,
    /// What earlier builds wrote; Windows still migrates seeds in this form.
    #[cfg(test)]
    WindowsLegacy,
}

pub(super) fn render(config: &SeedConfig) -> Result<Zeroizing<Vec<u8>>, SeedError> {
    render_selected(config, None)
}
pub(super) fn render_bridge(
    config: &SeedConfig,
    _bridge: &super::GuestBridge,
) -> Result<Zeroizing<Vec<u8>>, SeedError> {
    #[cfg(windows)]
    return render_selected(config, Some(BridgeStyle::Windows));
    #[cfg(not(windows))]
    return render_selected(config, Some(BridgeStyle::Mac));
}
#[cfg(test)]
pub(super) fn render_windows_legacy(config: &SeedConfig) -> Result<Zeroizing<Vec<u8>>, SeedError> {
    render_selected(config, Some(BridgeStyle::WindowsLegacy))
}
fn render_selected(
    config: &SeedConfig,
    bridge: Option<BridgeStyle>,
) -> Result<Zeroizing<Vec<u8>>, SeedError> {
    let user = &config.user;
    let mut document = UserData {
        hostname: config.hostname(),
        manage_etc_hosts: true,
        // Debian's locale-gen ignores its argument and only builds what /etc/locale.gen
        // enables (nothing, in the cloud image), so cloud-init's locale module fails on
        // anything but C.UTF-8 and the first boot ends in "error - done". The instance
        // runtime generates and sets the locale over SSH instead (cm-instance).
        locale: false,
        timezone: &config.timezone,
        users: [User {
            name: &user.name,
            uid: user.uid,
            homedir: &user.home,
            shell: "/bin/bash",
            lock_passwd: true,
            sudo: "ALL=(ALL) NOPASSWD:ALL",
            ssh_authorized_keys: [&config.keys.authorized_key],
        }],
        disable_root: true,
        ssh_pwauth: false,
        ssh_deletekeys: true,
        // The schema rejects an empty list. With `ssh_keys` present cloud-init
        // writes those instead of generating, so this never creates a key.
        ssh_genkeytypes: ["ed25519"],
        ssh_keys: HostKeys {
            ed25519_private: &config.keys.host_private_key,
            ed25519_public: &config.keys.host_public_key,
        },
        bootcmd: vec![
            command(["mkdir", "-p", "/Users"]),
            shell(&format!(
                "getent group {gid} >/dev/null || groupadd -g {gid} cmhost",
                gid = user.gid
            )),
        ],
        write_files: write_files(config)?,
        // cloud-init marks this script done before running it, so a VM killed
        // mid-way never retries it: the critical steps go first, and
        // provisioning over SSH re-asserts them.
        runcmd: vec![
            shell(&format!(
                "usermod -aG \"$(getent group {gid} | cut -d: -f1)\" {name}",
                gid = user.gid,
                name = user.name
            )),
            shell(
                "systemctl is-active --quiet sshd-vsock.socket || systemctl enable --now cm-sshd-vsock.socket",
            ),
            // The guest is only reachable over vsock; no TCP listener needed.
            command(["systemctl", "disable", "--now", "ssh.service"]),
            command(["sysctl", "--system"]),
            command([
                "systemctl",
                "restart",
                "systemd-timesyncd.service",
                "systemd-resolved.service",
            ]),
            command(["update-grub"]),
        ],
        growpart: GrowPart {
            mode: "auto",
            devices: ["/"],
        },
        resize_rootfs: true,
        package_update: false,
        package_upgrade: false,
    };

    if let Some(style) = bridge {
        match style {
            #[cfg(windows)]
            BridgeStyle::Windows => {
                document
                    .bootcmd
                    .push(shell(&super::windows_bootstrap::script(
                        config.instance_id,
                        user.uid,
                        user.gid,
                    )))
            }
            #[cfg(not(windows))]
            BridgeStyle::Mac => document.bootcmd.push(shell(&super::mac_bootstrap::script(
                config.instance_id,
                user.uid,
                user.gid,
            ))),
            #[cfg(test)]
            BridgeStyle::WindowsLegacy => {
                document
                    .bootcmd
                    .push(shell(super::windows_bootstrap::LEGACY_SCRIPT));
                document.write_files.extend(bridge_units(config));
            }
        }
        document.runcmd.retain(|command| {
            !command
                .iter()
                .any(|arg| arg.contains("cm-sshd-vsock") || arg == "ssh.service")
        });
        match style {
            #[cfg(windows)]
            BridgeStyle::Windows => {}
            #[cfg(not(windows))]
            BridgeStyle::Mac => document.runcmd.push(command([
                "systemctl",
                "disable",
                "--now",
                "ssh.service",
                "ssh.socket",
            ])),
            #[cfg(test)]
            BridgeStyle::WindowsLegacy => document.runcmd.push(shell("systemctl disable --now ssh.service ssh.socket cm-sshd-vsock.socket 2>/dev/null || true; systemctl daemon-reload; systemctl enable --now cm-sshd-management.service cm-guest-bridge.service")),
        }
    }
    let mut output = Zeroizing::new(Vec::with_capacity(OUTPUT_CAPACITY));
    output.extend_from_slice(b"#cloud-config\n");
    serde_json::to_writer_pretty(&mut *output, &document).map_err(|error| SeedError::Io {
        context: "encoding user-data",
        source: error.into(),
    })?;
    output.push(b'\n');
    if output.len() > OUTPUT_CAPACITY {
        return Err(SeedError::Invalid("user-data is unexpectedly large".into()));
    }
    Ok(output)
}

fn write_files(config: &SeedConfig) -> Result<Vec<WriteFile>, SeedError> {
    let seed_info = serde_json::to_string_pretty(&serde_json::json!({
        "format": 1,
        "instance_id": config.instance_name(),
        "user": config.user.name,
        "uid": config.user.uid,
        "gid": config.user.gid,
        "home": config.user.home,
    }))
    .map_err(|error| SeedError::Io {
        context: "encoding seed.json",
        source: error.into(),
    })?;
    Ok(vec![
        file(
            "/etc/ssh/sshd_config.d/50-cm.conf",
            "MaxSessions 256\n\
             PasswordAuthentication no\n\
             KbdInteractiveAuthentication no\n\
             PermitRootLogin no\n\
             AllowTcpForwarding local\n\
             X11Forwarding no\n\
             PrintMotd no\n\
             UseDNS no\n\
             AcceptEnv LANG LC_* COLORTERM\n",
        ),
        file(
            "/etc/sysctl.d/60-cm.conf",
            "net.ipv6.conf.all.disable_ipv6 = 1\n\
             net.ipv6.conf.default.disable_ipv6 = 1\n\
             net.ipv6.conf.lo.disable_ipv6 = 0\n",
        ),
        file(
            "/etc/systemd/timesyncd.conf.d/50-cm.conf",
            &format!(
                "[Time]\nNTP={}\nFallbackNTP=\nPollIntervalMaxSec=256\n",
                config.network.ntp
            ),
        ),
        file(
            "/etc/systemd/resolved.conf.d/50-cm.conf",
            "[Resolve]\nLLMNR=no\nMulticastDNS=no\n",
        ),
        file(
            "/etc/default/grub.d/99-cm.cfg",
            "GRUB_CMDLINE_LINUX=\"$GRUB_CMDLINE_LINUX console=hvc0\"\n",
        ),
        file(
            "/etc/apt/apt.conf.d/80-cm-retries",
            "Acquire::Retries \"5\";\n",
        ),
        file(super::JOURNALD_DROP_IN_PATH, super::JOURNALD_DROP_IN),
        file("/etc/cm/seed.json", &format!("{seed_info}\n")),
        // Fallback when systemd-ssh-generator does not provide sshd-vsock.socket.
        file(
            "/etc/systemd/system/cm-sshd-vsock.socket",
            "[Unit]\n\
             Description=OpenSSH server on AF_VSOCK port 22\n\
             ConditionVirtualization=vm\n\
             \n\
             [Socket]\n\
             ListenStream=vsock::22\n\
             Accept=yes\n\
             \n\
             [Install]\n\
             WantedBy=sockets.target\n",
        ),
        file(
            "/etc/systemd/system/cm-sshd-vsock@.service",
            "[Unit]\n\
             Description=OpenSSH per-connection server on AF_VSOCK\n\
             \n\
             [Service]\n\
             ExecStart=-/usr/sbin/sshd -i\n\
             StandardInput=socket\n\
             RuntimeDirectory=sshd\n\
             RuntimeDirectoryPreserve=yes\n",
        ),
    ])
}

#[cfg(test)]
fn bridge_units(config: &SeedConfig) -> Vec<WriteFile> {
    vec![
        file(
            "/etc/systemd/system/cm-sshd-management.service",
            "[Unit]\nDescription=OpenSSH on private management loopback\nAfter=cloud-config.service\n[Service]\nExecStartPre=/usr/bin/install -d -m 0755 /run/sshd\nExecStart=/usr/sbin/sshd -D -e -o ListenAddress=127.0.0.1 -p 22\nRestart=on-failure\n[Install]\nWantedBy=multi-user.target\n",
        ),
        file(
            "/etc/systemd/system/cm-guest-bridge.service",
            &format!(
                "[Unit]\nDescription=Private serial management and live shares\nAfter=cloud-config.service\n[Service]\nExecStart=/usr/local/libexec/cm-guest-bridge --instance {} --uid {} --gid {}\nRestart=on-failure\nRestartSec=1\n[Install]\nWantedBy=multi-user.target\n",
                config.instance_id, config.user.uid, config.user.gid
            ),
        ),
    ]
}

fn file(path: &'static str, content: &str) -> WriteFile {
    WriteFile {
        path,
        content: content.to_owned(),
        owner: "root:root",
        permissions: "0644",
    }
}

fn command<const N: usize>(arguments: [&str; N]) -> Vec<String> {
    arguments
        .iter()
        .map(|argument| (*argument).to_owned())
        .collect()
}

fn shell(script: &str) -> Vec<String> {
    command(["sh", "-c", script])
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use super::super::tests::sample_config;
    use super::*;

    fn rendered() -> Value {
        let text = render(&sample_config()).unwrap();
        let text = std::str::from_utf8(&text).unwrap();
        let body = text
            .strip_prefix("#cloud-config\n")
            .expect("cloud-config header");
        serde_json::from_str(body).unwrap()
    }

    #[test]
    fn creates_one_user_mirroring_the_mac() {
        let value = rendered();
        assert_eq!(value["users"].as_array().unwrap().len(), 1);
        let user = &value["users"][0];
        assert_eq!(user["name"], "zoe");
        assert_eq!(user["uid"], 501);
        assert_eq!(user["homedir"], "/Users/me");
        assert_eq!(user["lock_passwd"], true);
        assert_eq!(user["sudo"], "ALL=(ALL) NOPASSWD:ALL");
        assert_eq!(
            user["ssh_authorized_keys"],
            json!(["ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIClient cm-client"])
        );
    }

    #[test]
    fn pins_the_host_key_and_disables_other_logins() {
        let value = rendered();
        assert_eq!(value["ssh_deletekeys"], true);
        assert_eq!(value["ssh_genkeytypes"], json!(["ed25519"]));
        assert_eq!(value["ssh_pwauth"], false);
        assert_eq!(value["disable_root"], true);
        assert!(
            value["ssh_keys"]["ed25519_private"]
                .as_str()
                .unwrap()
                .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn a_mac_bridge_seed_installs_the_bridge_and_keeps_no_tcp_sshd() {
        let bridge = super::super::GuestBridge {
            helper: Vec::new(),
            helper_sha256: [0; 32],
            packages: Vec::new(),
            previous_helpers: Vec::new(),
        };
        let text = render_bridge(&sample_config(), &bridge).unwrap();
        let value: Value =
            serde_json::from_slice(text.strip_prefix(b"#cloud-config\n").unwrap()).unwrap();
        let script = value["bootcmd"].as_array().unwrap().last().unwrap()[2]
            .as_str()
            .unwrap();
        assert!(script.contains(super::super::mac_bootstrap::MARKER));
        let runcmd = value["runcmd"].to_string();
        assert!(!runcmd.contains("cm-sshd-vsock"));
        assert!(runcmd.contains("ssh.service"));
    }

    #[test]
    fn keeps_the_legacy_windows_bootstrap_for_migration_tests() {
        use sha2::{Digest, Sha256};

        let text = render_windows_legacy(&sample_config()).unwrap();
        let value: Value =
            serde_json::from_slice(text.strip_prefix(b"#cloud-config\n").unwrap()).unwrap();
        let script = value["bootcmd"].as_array().unwrap().last().unwrap()[2]
            .as_str()
            .unwrap();
        assert_eq!(script, super::super::windows_bootstrap::LEGACY_SCRIPT);
        assert_eq!(
            Sha256::digest(script.as_bytes())
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
            "82afc62f96db14313156dec9c61a70e69354b46fed1688100959a5ae8bcabf0d"
        );
        assert!(
            value["runcmd"]
                .to_string()
                .contains("enable --now cm-sshd-management.service cm-guest-bridge.service")
        );
    }

    #[test]
    fn never_installs_packages_or_orders_after_cloud_final() {
        let text = String::from_utf8(render(&sample_config()).unwrap().to_vec()).unwrap();
        let value = rendered();
        assert_eq!(value["package_update"], false);
        assert_eq!(value["package_upgrade"], false);
        assert!(value.get("packages").is_none());
        assert!(!text.contains("cloud-final"));
    }

    /// Pins what decides cloud-init's first-boot status: on the Debian 13 image,
    /// `locale: en_US.UTF-8` made `update-locale` exit 255 and the boot end in
    /// "error - done". `false` makes cc_locale skip itself (schema-valid).
    #[test]
    fn leaves_the_locale_to_the_runtime_so_the_first_boot_is_clean() {
        let value = rendered();
        assert_eq!(value["locale"], json!(false));
        assert_eq!(value["timezone"], "Asia/Taipei");
        let commands = format!("{} {}", value["bootcmd"], value["runcmd"]);
        assert!(!commands.contains("locale"), "{commands}");
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "bootcmd",
                "disable_root",
                "growpart",
                "hostname",
                "locale",
                "manage_etc_hosts",
                "package_update",
                "package_upgrade",
                "resize_rootfs",
                "runcmd",
                "ssh_deletekeys",
                "ssh_genkeytypes",
                "ssh_keys",
                "ssh_pwauth",
                "timezone",
                "users",
                "write_files",
            ]
        );
    }

    #[test]
    fn writes_the_expected_drop_ins() {
        let value = rendered();
        let paths: Vec<&str> = value["write_files"]
            .as_array()
            .unwrap()
            .iter()
            .map(|file| file["path"].as_str().unwrap())
            .collect();
        for expected in [
            "/etc/ssh/sshd_config.d/50-cm.conf",
            "/etc/sysctl.d/60-cm.conf",
            "/etc/systemd/timesyncd.conf.d/50-cm.conf",
            "/etc/systemd/resolved.conf.d/50-cm.conf",
            "/etc/default/grub.d/99-cm.cfg",
            "/etc/cm/seed.json",
            "/etc/systemd/system/cm-sshd-vsock.socket",
        ] {
            assert!(paths.contains(&expected), "{expected} missing");
        }
        let journal = value["write_files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|file| file["path"] == super::super::JOURNALD_DROP_IN_PATH)
            .expect("the journal drop-in");
        assert_eq!(journal["content"], super::super::JOURNALD_DROP_IN);
        let runcmd = value["runcmd"].to_string();
        assert!(runcmd.contains("enable --now cm-sshd-vsock.socket"));
        assert!(runcmd.contains(r#""disable","--now","ssh.service""#));
    }
}
