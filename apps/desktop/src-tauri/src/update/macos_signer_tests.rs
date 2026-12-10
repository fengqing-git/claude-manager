//! Which signatures the installed app accepts for its update: the requirement it carries itself.
//! A Developer ID app's names the team, not the certificate, so the certificate that replaces an
//! expired one (Developer ID certificates last five years) still updates it. The certificates
//! here are made for the test and live in a keychain of their own, deleted afterwards.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::super::test_bundles::{bundle, run};
use super::*;

const IDENTIFIER: &str = "dev.zoe.claude-manager.signer-test";
const OPENSSL: &str = "/usr/bin/openssl";
const SECURITY: &str = "/usr/bin/security";

/// What `codesign --display --requirements -` prints for an app signed with a Developer ID
/// Application certificate of team 6ZFGXDJSXR: Apple's chain and the team, no certificate hash.
const DEVELOPER_ID: &str = "Executable=/Applications/Claude Manager.app/Contents/MacOS/claude-manager\n\
    designated => identifier \"dev.zoe.claude-manager\" and anchor apple generic and \
    certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and \
    certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and \
    certificate leaf[subject.OU] = \"6ZFGXDJSXR\"\n";

#[test]
fn a_developer_id_app_requires_its_team_and_not_its_certificate() {
    let requirement = designated_requirement(DEVELOPER_ID).unwrap().unwrap();
    assert!(
        requirement.starts_with("=identifier \"dev.zoe.claude-manager\" and anchor apple generic")
    );
    assert!(requirement.ends_with("certificate leaf[subject.OU] = \"6ZFGXDJSXR\""));
    for pin in ["certificate leaf = H", "certificate root = H", "cdhash"] {
        assert!(!requirement.contains(pin), "{requirement}");
    }
    // codesign -R takes it as written, comments included.
    let compiled = cm_platform::std_child_output(Command::new("/usr/bin/csreq").args([
        "-r",
        &requirement,
        "-b",
        "/dev/null",
    ]))
    .unwrap();
    assert!(compiled.status.success(), "{compiled:?}");
}

/// A keychain of its own with signing identities made here; deleted on drop.
struct Keychain {
    dir: tempfile::TempDir,
    path: PathBuf,
}

impl Keychain {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("signer-test.keychain-db");
        run(Command::new(SECURITY)
            .args(["create-keychain", "-p", "test"])
            .arg(&path));
        run(Command::new(SECURITY)
            .args(["unlock-keychain", "-p", "test"])
            .arg(&path));
        run(Command::new(SECURITY)
            .arg("set-keychain-settings")
            .arg(&path));
        Self { dir, path }
    }

    /// A self-signed code signing identity whose subject has the organizational unit `team`, as
    /// Apple writes the Team ID into a Developer ID certificate; returns its SHA-1.
    fn identity(&self, name: &str, team: &str) -> String {
        let folder = self.dir.path();
        let config = folder.join("openssl.cnf");
        std::fs::write(
            &config,
            "[req]\ndistinguished_name = dn\nx509_extensions = leaf\n[dn]\n[leaf]\n\
             basicConstraints = critical,CA:false\nkeyUsage = critical,digitalSignature\n\
             extendedKeyUsage = critical,codeSigning\n",
        )
        .unwrap();
        let (key, certificate, bundle) = (
            folder.join(format!("{name}.key")),
            folder.join(format!("{name}.pem")),
            folder.join(format!("{name}.p12")),
        );
        run(Command::new(OPENSSL)
            .args([
                "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-keyout",
            ])
            .arg(&key)
            .arg("-out")
            .arg(&certificate)
            .arg("-config")
            .arg(&config)
            .args([
                "-subj",
                &format!("/CN=Developer ID Application: Test {name} ({team})/OU={team}"),
            ]));
        run(Command::new(OPENSSL)
            .args(["pkcs12", "-export", "-passout", "pass:test", "-inkey"])
            .arg(&key)
            .arg("-in")
            .arg(&certificate)
            .arg("-out")
            .arg(&bundle));
        run(Command::new(SECURITY)
            .arg("import")
            .arg(&bundle)
            .arg("-k")
            .arg(&self.path)
            .args(["-P", "test", "-T", "/usr/bin/codesign"]));
        run(Command::new(SECURITY)
            .args([
                "set-key-partition-list",
                "-S",
                "apple-tool:,apple:",
                "-s",
                "-k",
                "test",
            ])
            .arg(&self.path));
        let fingerprint = cm_platform::std_child_output(
            Command::new(OPENSSL)
                .args(["x509", "-noout", "-fingerprint", "-sha1", "-in"])
                .arg(&certificate),
        )
        .unwrap();
        String::from_utf8_lossy(&fingerprint.stdout)
            .trim()
            .rsplit('=')
            .next()
            .unwrap()
            .replace(':', "")
    }

    /// Signs `app` with `identity`, its designated requirement naming `team` as a Developer ID
    /// app's does (Apple's anchor cannot be had here).
    fn sign(&self, app: &Path, identity: &str, team: &str) {
        run(Command::new("/usr/bin/codesign")
            .args(["--force", "--timestamp=none", "--keychain"])
            .arg(&self.path)
            .args(["--sign", identity])
            .arg(format!(
                "-r=designated => identifier \"{IDENTIFIER}\" and certificate leaf[subject.OU] = \"{team}\""
            ))
            .arg(app));
    }
}

impl Drop for Keychain {
    fn drop(&mut self) {
        let _ = cm_platform::std_child_output(
            Command::new(SECURITY)
                .arg("delete-keychain")
                .arg(&self.path),
        );
    }
}

#[test]
fn the_certificate_that_replaces_an_expired_one_still_updates_the_app() {
    let keychain = Keychain::new();
    let folder = tempfile::tempdir().unwrap();
    let make = |name: &str, team: &str| {
        let identity = keychain.identity(name, team);
        let place = folder.path().join(name);
        std::fs::create_dir_all(&place).unwrap();
        let app = bundle(&place, IDENTIFIER, "0.2.0");
        keychain.sign(&app, &identity, team);
        app
    };
    let installed = make("expiring", "TESTTEAM01");
    let renewed = make("renewed", "TESTTEAM01");
    let other_team = make("other", "TESTTEAM02");

    let requirement = signing_requirement(&installed).unwrap().unwrap();
    assert_eq!(
        requirement,
        format!("=identifier \"{IDENTIFIER}\" and certificate leaf[subject.OU] = TESTTEAM01")
    );
    check_same_app(&renewed, &installed).unwrap();
    let refused = check_same_app(&other_team, &installed).unwrap_err();
    assert!(
        refused
            .message
            .contains("not signed by the same certificate"),
        "{refused:?}"
    );
    // An app whose own requirement pins its certificate (as the self-signed releases' did)
    // refuses the renewed one.
    let pinned = folder.path().join("pinned");
    std::fs::create_dir_all(&pinned).unwrap();
    let pinned = bundle(&pinned, IDENTIFIER, "0.1.0");
    let identity = keychain.identity("pinned", "TESTTEAM01");
    run(Command::new("/usr/bin/codesign")
        .args(["--force", "--timestamp=none", "--keychain"])
        .arg(&keychain.path)
        .args(["--sign", &identity])
        .arg(&pinned));
    assert!(
        signing_requirement(&pinned)
            .unwrap()
            .unwrap()
            .contains("certificate leaf = H")
    );
    assert!(check_same_app(&renewed, &pinned).is_err());
}
