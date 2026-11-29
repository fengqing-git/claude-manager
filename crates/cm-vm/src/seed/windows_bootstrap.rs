#[cfg(any(windows, test))]
pub(super) const LEGACY_SCRIPT: &str = "install -d -m 0700 /run/cm-seed; mount -o ro /dev/disk/by-label/CIDATA /run/cm-seed; sha256sum -c /run/cm-seed/cm-checksums || exit 1; set --; for package in /run/cm-seed/*.deb; do name=$(dpkg-deb -f \"$package\" Package); version=$(dpkg-deb -f \"$package\" Version); installed=$(dpkg-query -W -f='${Version}' \"$name\" 2>/dev/null || true); if [ -n \"$installed\" ] && dpkg --compare-versions \"$installed\" ge \"$version\"; then continue; fi; set -- \"$@\" \"$package\"; done; if [ \"$#\" -gt 0 ]; then DEBIAN_FRONTEND=noninteractive apt-get -o Acquire::Retries=0 --no-download --no-install-recommends install -y \"$@\" || exit 1; fi; install -D -o root -g root -m 0755 /run/cm-seed/cm-bridge /usr/local/libexec/cm-guest-bridge; umount /run/cm-seed";

#[cfg(any(windows, test))]
pub(super) const VERSION_MARKER: &str = "# cm-windows-offline-bootstrap-v1";

#[cfg(any(windows, test))]
pub(super) fn script(instance: uuid::Uuid, uid: u32, gid: u32) -> String {
    format!(
        r#"{VERSION_MARKER}
set -eu
umask 077
printf '%s\n' 'cloud-init cm-windows-offline-bootstrap-v1: begin'
seed=/run/cm-seed
cache=
mounted=0
cleanup() {{
    result=$?
    trap - EXIT HUP INT TERM
    if [ -n "$cache" ]; then rm -rf -- "$cache" || result=1; fi
    if [ "$mounted" -eq 1 ]; then umount "$seed" || result=1; fi
    exit "$result"
}}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
install -d -m 0700 "$seed"
mount -o ro /dev/disk/by-label/CIDATA "$seed"
mounted=1
sha256sum -c "$seed/cm-checksums"
cache=$(mktemp -d /run/cm-apt.XXXXXX)
set --
for package in "$seed"/*.deb; do
    name=$(dpkg-deb -f "$package" Package)
    version=$(dpkg-deb -f "$package" Version)
    architecture=$(dpkg-deb -f "$package" Architecture)
    case "$name" in ''|*[!a-z0-9+.-]*) exit 1;; esac
    case "$version" in ''|*[!a-zA-Z0-9.+:~-]*) exit 1;; esac
    case "$architecture" in amd64|all) ;; *) exit 1;; esac
    installed=$(dpkg-query -W -f='${{db:Status-Status}} ${{Version}}' "$name" 2>/dev/null || true)
    case "$installed" in
        'installed '*)
            installed=${{installed#installed }}
            if dpkg --compare-versions "$installed" ge "$version"; then
                continue
            else
                comparison=$?
                [ "$comparison" -eq 1 ]
            fi
            ;;
    esac
    encoded_version=$(printf '%s' "$version" | sed 's/:/%3a/g')
    archive="$cache/${{name}}_${{encoded_version}}_${{architecture}}.deb"
    [ ! -e "$archive" ]
    cp -- "$package" "$archive"
    set -- "$@" "$package"
done
if [ "$#" -gt 0 ]; then
    DEBIAN_FRONTEND=noninteractive apt-get \
        -o Acquire::Retries=0 \
        -o "Dir::Cache::archives=$cache" \
        -o Dir::Cache::pkgcache= \
        -o Dir::Cache::srcpkgcache= \
        -o APT::Get::allow-downgrades=false \
        -o APT::Get::allow-change-held-packages=false \
        --no-download --no-remove --no-install-recommends install -y "$@"
fi
install -D -o root -g root -m 0755 "$seed/cm-bridge" /usr/local/libexec/cm-guest-bridge
install -d -m 0755 /etc/systemd/system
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
Description=Private serial management and live shares
After=cloud-config.service
[Service]
ExecStart=/usr/local/libexec/cm-guest-bridge --instance {instance} --uid {uid} --gid {gid}
Restart=on-failure
RestartSec=1
[Install]
WantedBy=multi-user.target
CM_BRIDGE_UNIT
systemctl disable --now ssh.service ssh.socket cm-sshd-vsock.socket 2>/dev/null || true
systemctl daemon-reload
systemctl enable cm-sshd-management.service cm-guest-bridge.service
systemctl --no-block start cm-sshd-management.service cm-guest-bridge.service
printf '%s\n' 'cloud-init cm-windows-offline-bootstrap-v1: ready'
"#
    )
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    use super::*;

    const MOCK: &str = r#"#!/bin/sh
set -eu
command=${0##*/}
printf '%s' "$command" >> "$CM_TEST_LOG"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$CM_TEST_LOG"; done
printf '\n' >> "$CM_TEST_LOG"
case "$command" in
    mount|umount) ;;
    sha256sum) [ "$CM_TEST_FAIL" != hash ];;
    dpkg-deb)
        case "${2##*/}" in
            epoch.deb) metadata='fuse3 3:3.17.2-3 amd64';;
            equal.deb) metadata='equal 1.0 all';;
            newer.deb) metadata='newer 1.0 amd64';;
            old.deb) metadata='old 2.0 amd64';;
            partial.deb) metadata='partial 1.0 amd64';;
            *) exit 1;;
        esac
        set -- "$3" $metadata
        case "$1" in Package) printf '%s\n' "$2";; Version) printf '%s\n' "$3";; Architecture) printf '%s\n' "$4";; esac
        ;;
    dpkg-query)
        case "$3" in
            equal) printf '%s\n' 'installed 1.0';;
            newer) printf '%s\n' 'installed 2.0';;
            old) printf '%s\n' 'installed 1.0';;
            partial) printf '%s\n' 'unpacked 1.0';;
            *) exit 1;;
        esac
        ;;
    dpkg)
        [ "$2" = "$4" ] || [ "$2" = 2.0 -a "$4" = 1.0 ]
        ;;
    apt-get)
        [ "$CM_TEST_FAIL" != apt ]
        find "$CM_TEST_ROOT" -name '*.deb' -path '*/cm-apt.*/*' | sort >> "$CM_TEST_LOG"
        ;;
    install)
        if [ "$1" = -d ]; then
            shift 3
            mkdir -p "$@"
        else
            [ "$CM_TEST_FAIL" != helper ]
        fi
        ;;
    cp)
        [ "$CM_TEST_FAIL" != copy ]
        /bin/cp "$@"
        ;;
    systemctl)
        [ "$CM_TEST_FAIL" != systemctl ]
        ;;
    *) exit 1;;
esac
"#;

    struct Run {
        directory: tempfile::TempDir,
        output: std::process::Output,
        log: String,
    }

    fn run(packages: &[&str], failure: &str) -> Run {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        let bin = root.join("bin");
        let seed = root.join("seed");
        std::fs::create_dir(&bin).unwrap();
        std::fs::create_dir(&seed).unwrap();
        for name in [
            "mount",
            "umount",
            "sha256sum",
            "dpkg-deb",
            "dpkg-query",
            "dpkg",
            "apt-get",
            "install",
            "cp",
            "systemctl",
        ] {
            let path = bin.join(name);
            std::fs::write(&path, MOCK).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        for package in packages {
            std::fs::write(seed.join(package), package).unwrap();
        }
        std::fs::write(seed.join("cm-checksums"), "test fixture").unwrap();
        std::fs::write(seed.join("cm-bridge"), "test fixture").unwrap();
        let script = script(uuid::Uuid::from_u128(1), 1000, 1001)
            .replace("/run/cm-seed", seed.to_str().unwrap())
            .replace("/run/cm-apt.", &format!("{}/cm-apt.", root.display()))
            .replace("/etc/systemd/system", &format!("{}/units", root.display()))
            .replace("/usr/local/libexec", &format!("{}/libexec", root.display()));
        let log_path = root.join("commands");
        let output = cm_platform::std_child_output(
            Command::new("/bin/sh")
                .arg("-c")
                .arg(script)
                .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
                .env("CM_TEST_ROOT", root)
                .env("CM_TEST_LOG", &log_path)
                .env("CM_TEST_FAIL", failure),
        )
        .unwrap();
        let log = std::fs::read_to_string(log_path).unwrap();
        Run {
            directory,
            output,
            log,
        }
    }

    fn position(log: &str, command: &str) -> usize {
        log.find(command)
            .unwrap_or_else(|| panic!("missing {command}: {log}"))
    }

    fn cache_was_removed(path: &Path) -> bool {
        std::fs::read_dir(path).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("cm-apt.")
        })
    }

    #[test]
    fn verifies_before_installing_and_uses_private_epoch_encoded_archives() {
        let run = run(&["epoch.deb", "old.deb", "equal.deb", "newer.deb"], "");
        assert!(run.output.status.success(), "{:?}", run.output);
        let log = &run.log;
        assert!(position(log, "sha256sum") < position(log, "dpkg-deb"));
        assert!(position(log, "apt-get") < position(log, "install <-D>"));
        let apt = log
            .lines()
            .find(|line| line.starts_with("apt-get"))
            .unwrap();
        for expected in [
            "<--no-download>",
            "<--no-remove>",
            "<--no-install-recommends>",
            "<APT::Get::allow-downgrades=false>",
            "<APT::Get::allow-change-held-packages=false>",
            "<Dir::Cache::pkgcache=>",
            "<Dir::Cache::srcpkgcache=>",
            "/epoch.deb>",
            "/old.deb>",
        ] {
            assert!(apt.contains(expected), "{expected}: {apt}");
        }
        assert!(!apt.contains("equal.deb") && !apt.contains("newer.deb"));
        assert!(log.contains("/fuse3_3%3a3.17.2-3_amd64.deb"));
        assert!(log.contains("/old_2.0_amd64.deb"));
        assert!(!log.contains("/var/cache/apt"));
        assert!(cache_was_removed(run.directory.path()));
        assert!(log.lines().last().unwrap().starts_with("umount "));
    }

    #[test]
    fn preserves_newer_packages_and_repairs_unconfigured_same_versions() {
        let skip = run(&["equal.deb", "newer.deb"], "");
        assert!(skip.output.status.success());
        assert!(!skip.log.contains("apt-get"));
        let partial = run(&["partial.deb"], "");
        assert!(partial.output.status.success());
        assert!(partial.log.contains("apt-get"));
        assert!(partial.log.contains("/partial_1.0_amd64.deb"));
    }

    #[test]
    fn verification_copy_and_package_failures_never_install_the_helper() {
        for failure in ["hash", "copy", "apt"] {
            let run = run(&["epoch.deb"], failure);
            assert!(!run.output.status.success(), "{failure}");
            let output = String::from_utf8(run.output.stdout).unwrap();
            assert!(output.contains("cloud-init cm-windows-offline-bootstrap-v1: begin"));
            assert!(!output.contains("cm-windows-offline-bootstrap-v1: ready"));
            assert!(!run.log.contains("install <-D>"), "{failure}: {}", run.log);
            assert!(!run.log.contains("systemctl"), "{failure}: {}", run.log);
            assert!(cache_was_removed(run.directory.path()));
            assert!(run.log.lines().last().unwrap().starts_with("umount "));
            if failure == "hash" {
                assert!(!run.log.contains("dpkg-deb"));
            }
        }
    }

    #[test]
    fn installs_matching_units_and_starts_without_blocking_cloud_config() {
        let run = run(&["epoch.deb"], "");
        assert!(run.output.status.success());
        let units = run.directory.path().join("units");
        let ssh = std::fs::read_to_string(units.join("cm-sshd-management.service")).unwrap();
        let bridge = std::fs::read_to_string(units.join("cm-guest-bridge.service")).unwrap();
        assert!(ssh.contains("After=cloud-config.service\n"));
        assert!(ssh.contains("ListenAddress=127.0.0.1 -p 22\n"));
        assert!(
            bridge.contains(
                "--instance 00000000-0000-0000-0000-000000000001 --uid 1000 --gid 1001\n"
            )
        );
        assert!(run.log.contains(
            "systemctl <--no-block> <start> <cm-sshd-management.service> <cm-guest-bridge.service>"
        ));
        assert!(!run.log.contains("systemctl <enable> <--now>"));
        assert!(
            String::from_utf8(run.output.stdout)
                .unwrap()
                .contains("cm-windows-offline-bootstrap-v1: ready")
        );
        assert!(script(uuid::Uuid::nil(), 1, 1).starts_with(VERSION_MARKER));
    }
}
