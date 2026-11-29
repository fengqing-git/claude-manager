//! Installs the serial management bridge from the seed. `bootcmd` runs on every boot and
//! NoCloud re-reads the seed each time, which is how an account made before QEMU gets it.

use uuid::Uuid;

pub(super) const MARKER: &str = "# cm-macos-bridge-bootstrap-v1";

/// Deliberately leaves vsock's sshd alone: there is no vsock under QEMU, and the disk can still
/// go back to an older app that needs it.
pub(super) fn script(instance: Uuid, uid: u32, gid: u32) -> String {
    format!(
        r#"{MARKER}
set -eu
umask 077
seed=/run/cm-seed
mounted=0
cleanup() {{
    result=$?
    trap - EXIT HUP INT TERM
    if [ "$mounted" -eq 1 ]; then umount "$seed" || result=1; fi
    exit "$result"
}}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
install -d -m 0700 "$seed"
mount -o ro /dev/disk/by-label/CIDATA "$seed"
mounted=1
sha256sum -c "$seed/cm-checksums"
install -D -o root -g root -m 0755 "$seed/cm-bridge" /usr/local/libexec/cm-guest-bridge
install -d -m 0755 /etc/systemd/system
umask 022
cat > /etc/systemd/system/cm-sshd-management.service <<'CM_SSH_UNIT'
[Unit]
Description=OpenSSH on private management loopback
After=cloud-config.service
[Service]
ExecStartPre=/usr/bin/install -d -m 0755 /run/sshd
ExecStart=/usr/sbin/sshd -D -e -o ListenAddress=127.0.0.1 -p 22
Restart=on-failure
[Install]
WantedBy=multi-user.target
CM_SSH_UNIT
cat > /etc/systemd/system/cm-guest-bridge.service <<'CM_BRIDGE_UNIT'
[Unit]
Description=Private serial management
ConditionPathExists=/dev/virtio-ports/org.claude-manager.management
[Service]
ExecStart=/usr/local/libexec/cm-guest-bridge --instance {instance} --uid {uid} --gid {gid}
Restart=on-failure
RestartSec=1
[Install]
WantedBy=multi-user.target
CM_BRIDGE_UNIT
systemctl daemon-reload
systemctl enable cm-sshd-management.service cm-guest-bridge.service
systemctl --no-block start cm-sshd-management.service cm-guest-bridge.service
"#
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_script_checks_before_installing_and_keeps_vsock() {
        let text = script(
            Uuid::parse_str("7d939e43-15f4-4f7d-84a3-53f180ca9f15").unwrap(),
            501,
            20,
        );
        let checks = text.find("sha256sum -c").unwrap();
        let installs = text.find("/usr/local/libexec/cm-guest-bridge\n").unwrap();
        assert!(checks < installs);
        assert!(
            text.contains("--instance 7d939e43-15f4-4f7d-84a3-53f180ca9f15 --uid 501 --gid 20")
        );
        assert!(!text.contains("vsock"));
        assert!(!text.contains("disable"));
    }

    #[test]
    fn the_script_is_valid_shell() {
        let text = script(Uuid::nil(), 501, 20);
        let mut command = std::process::Command::new("/bin/sh");
        command.args(["-n", "-c", &text]);
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        assert!(child.wait().unwrap().success());
    }
}
