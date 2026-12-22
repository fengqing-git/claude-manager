use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

use super::super::Environment;
use super::script;

const MOCK: &str = r#"#!/bin/sh
set -eu
command=${0##*/}
printf '%s' "$command" >> "$CM_TEST_LOG"
for argument in "$@"; do printf ' <%s>' "$argument" >> "$CM_TEST_LOG"; done
printf '\n' >> "$CM_TEST_LOG"
case "$command" in
    timedatectl)
        [ "$CM_TEST_FAIL" != bus ] || exit 15
        case "$1" in
            show) cat "$CM_TEST_ROOT/timezone";;
            set-timezone) printf '%s\n' "$2" > "$CM_TEST_ROOT/timezone";;
            *) exit 90;;
        esac
        ;;
    locale)
        [ "$#" -eq 1 ] && [ "$1" = -a ]
        cat "$CM_TEST_ROOT/installed-locales"
        ;;
    locale-gen)
        [ "$#" -eq 0 ]
        [ "$CM_TEST_FAIL" != generate ] || exit 11
        printf '%s.utf8\n' "${CM_TEST_LOCALE%.UTF-8}" >> "$CM_TEST_ROOT/installed-locales"
        ;;
    update-locale)
        [ "$#" -eq 3 ] && [ "$1" = --locale-file ]
        [ "$2" = "$CM_TEST_ROOT/etc/locale.conf" ] && [ "$3" = "LANG=$CM_TEST_LOCALE" ]
        [ "$CM_TEST_FAIL" != setter ] || exit 12
        [ "$CM_TEST_FAIL" != readback ] || exit 0
        sed '/^LANG=/d' "$2" > "$2.partial"
        printf '%s\n' "$3" >> "$2.partial"
        mv "$2.partial" "$2"
        ;;
    systemctl)
        [ "$#" -eq 1 ] && [ "$1" = daemon-reload ]
        grep -qxF "LANG=$CM_TEST_LOCALE" "$CM_TEST_ROOT/etc/locale.conf"
        [ "$CM_TEST_FAIL" != reload ] || exit 13
        ;;
    localectl) exit 14;;
    *) exit 90;;
esac
"#;

struct Fixture {
    directory: tempfile::TempDir,
    environment: Environment,
}

impl Fixture {
    fn new(locale: &str, installed: bool) -> Self {
        let directory = tempfile::tempdir().expect("create the locale fixture");
        let root = directory.path();
        let bin = root.join("bin");
        std::fs::create_dir(&bin).expect("create fixture commands");
        std::fs::create_dir(root.join("etc")).expect("create fixture settings");
        std::fs::create_dir_all(root.join("share/zoneinfo/America"))
            .expect("create fixture zoneinfo");
        std::fs::create_dir(root.join("share/i18n")).expect("create fixture i18n");
        std::fs::write(root.join("share/zoneinfo/America/Los_Angeles"), "zone")
            .expect("write fixture zoneinfo");
        std::fs::write(root.join("timezone"), "America/Los_Angeles\n")
            .expect("write the active fixture timezone");
        std::fs::write(root.join("etc/timezone"), "America/Los_Angeles\n")
            .expect("write the fixture timezone setting");
        std::fs::write(
            root.join("etc/locale.conf"),
            "LANG=C.UTF-8\nLC_TIME=de_DE.UTF-8\n",
        )
        .expect("write initial fixture locale settings");
        std::fs::write(root.join("etc/locale.gen"), "").expect("write fixture locale generation");
        std::fs::write(root.join("share/i18n/SUPPORTED"), "en_US.UTF-8 UTF-8\n")
            .expect("write supported fixture locales");
        std::fs::write(
            root.join("installed-locales"),
            if installed {
                format!("C.utf8\n{}.utf8\n", locale.trim_end_matches(".UTF-8"))
            } else {
                "C.utf8\n".to_owned()
            },
        )
        .expect("write installed fixture locales");
        for name in [
            "timedatectl",
            "locale",
            "locale-gen",
            "update-locale",
            "systemctl",
            "localectl",
        ] {
            let path = bin.join(name);
            std::fs::write(&path, MOCK).expect("write a fixture command");
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
                .expect("make a fixture command executable");
        }
        Self {
            directory,
            environment: Environment::new("America/Los_Angeles", locale)
                .expect("validate the fixture environment"),
        }
    }

    fn root(&self) -> &Path {
        self.directory.path()
    }

    fn run(&self, failure: &str) -> Output {
        let root = self.root().to_str().expect("use the UTF-8 fixture path");
        let script = script(&self.environment)
            .replace("/usr/share/", &format!("{root}/share/"))
            .replace("/etc/", &format!("{root}/etc/"));
        cm_platform::std_child_output(
            Command::new("/bin/sh")
                .args(["-c", &script])
                .env_clear()
                .env("PATH", format!("{root}/bin:/usr/bin:/bin"))
                .env("LC_ALL", "C")
                .env("CM_TEST_ROOT", root)
                .env("CM_TEST_LOG", self.root().join("commands"))
                .env("CM_TEST_LOCALE", &self.environment.locale)
                .env("CM_TEST_FAIL", failure),
        )
        .expect("run the isolated locale script")
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.root().join("commands")).unwrap_or_default()
    }

    fn configured_locale(&self) -> String {
        std::fs::read_to_string(self.root().join("etc/locale.conf"))
            .expect("read fixture locale settings")
    }
}

#[test]
fn generates_applies_verifies_and_reloads_without_dbus_authorization() {
    let fixture = Fixture::new("en_US.UTF-8", false);
    let output = fixture.run("");
    assert!(output.status.success(), "{output:?}");
    let log = fixture.log();
    assert!(log.contains("locale-gen\n"));
    assert!(log.contains("update-locale <--locale-file>"));
    assert!(log.contains("<LANG=en_US.UTF-8>\n"));
    assert!(!log.contains("localectl"));
    assert!(!log.contains("--reset") && !log.contains("--no-checks"));
    assert!(log.find("locale-gen\n").unwrap() < log.find("update-locale").unwrap());
    assert!(log.find("update-locale").unwrap() < log.find("systemctl <daemon-reload>").unwrap());
    assert_eq!(
        fixture.configured_locale(),
        "LC_TIME=de_DE.UTF-8\nLANG=en_US.UTF-8\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root().join("etc/locale.gen")).unwrap(),
        "en_US.UTF-8 UTF-8\n"
    );

    let output = fixture.run("");
    assert!(output.status.success(), "{output:?}");
    let log = fixture.log();
    assert_eq!(log.matches("locale-gen\n").count(), 1);
    assert_eq!(log.matches("update-locale").count(), 1);
    assert_eq!(log.matches("systemctl <daemon-reload>").count(), 2);
}

#[test]
fn already_applied_c_locale_needs_no_generation_or_setter() {
    let fixture = Fixture::new("C.UTF-8", true);
    let output = fixture.run("setter");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        fixture.log(),
        "timedatectl <show> <--property=Timezone> <--value>\nsystemctl <daemon-reload>\n"
    );
    assert_eq!(
        fixture.configured_locale(),
        "LANG=C.UTF-8\nLC_TIME=de_DE.UTF-8\n"
    );
}

#[test]
fn still_rejects_unknown_zones_and_unsupported_locales_before_setting() {
    let fixture = Fixture::new("en_US.UTF-8", true);
    std::fs::remove_file(fixture.root().join("share/zoneinfo/America/Los_Angeles")).unwrap();
    assert_eq!(fixture.run("").status.code(), Some(3));
    assert!(fixture.log().is_empty());

    let fixture = Fixture::new("zz_ZZ.UTF-8", false);
    assert_eq!(fixture.run("").status.code(), Some(4));
    assert!(!fixture.log().contains("update-locale"));
    assert!(!fixture.log().contains("systemctl"));
    assert_eq!(
        fixture.configured_locale(),
        "LANG=C.UTF-8\nLC_TIME=de_DE.UTF-8\n"
    );
}

#[test]
fn sets_the_time_zone_itself_while_timedatectl_gets_no_answer() {
    let zone = |fixture: &Fixture| {
        let link = std::fs::read_link(fixture.root().join("etc/localtime")).unwrap();
        let name = std::fs::read_to_string(fixture.root().join("etc/timezone")).unwrap();
        (link.to_str().unwrap().to_owned(), name)
    };
    let fixture = Fixture::new("en_US.UTF-8", true);
    let etc = fixture.root().join("etc");
    std::os::unix::fs::symlink("../usr/share/zoneinfo/Asia/Taipei", etc.join("localtime")).unwrap();
    std::fs::write(etc.join("timezone"), "Asia/Taipei\n").unwrap();
    let before = zone(&fixture);

    // A disk that takes nothing is the only thing left to fail.
    let writable = std::fs::metadata(&etc).unwrap().permissions();
    std::fs::set_permissions(&etc, std::fs::Permissions::from_mode(0o500)).unwrap();
    let output = fixture.run("bus");
    std::fs::set_permissions(&etc, writable).unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(zone(&fixture), before);

    let output = fixture.run("bus");
    assert!(output.status.success(), "{output:?}");
    let (link, name) = zone(&fixture);
    assert!(link.ends_with("/zoneinfo/America/Los_Angeles"), "{link}");
    assert_eq!(name, "America/Los_Angeles\n");
}

#[test]
fn propagates_generation_and_setter_failures_without_reloading() {
    for (failure, expected) in [("generate", 11), ("setter", 12)] {
        let fixture = Fixture::new("en_US.UTF-8", false);
        let output = fixture.run(failure);
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        assert!(!fixture.log().contains("systemctl"));
        assert_eq!(
            fixture.configured_locale(),
            "LANG=C.UTF-8\nLC_TIME=de_DE.UTF-8\n"
        );
    }
}

#[test]
fn rejects_a_successful_setter_whose_readback_does_not_match() {
    let fixture = Fixture::new("en_US.UTF-8", true);
    let output = fixture.run("readback");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(output.stderr, b"locale verification failed\n");
    assert!(!fixture.log().contains("systemctl"));
}

#[test]
fn propagates_reload_failure_after_verified_configuration() {
    let fixture = Fixture::new("en_US.UTF-8", true);
    let output = fixture.run("reload");
    assert_eq!(output.status.code(), Some(13), "{output:?}");
    assert!(fixture.log().contains("systemctl <daemon-reload>\n"));
    assert_eq!(
        fixture.configured_locale(),
        "LC_TIME=de_DE.UTF-8\nLANG=en_US.UTF-8\n"
    );
    let output = fixture.run("");
    assert!(output.status.success(), "{output:?}");
    let log = fixture.log();
    assert_eq!(log.matches("update-locale").count(), 1);
    assert_eq!(log.matches("systemctl <daemon-reload>").count(), 2);
}
