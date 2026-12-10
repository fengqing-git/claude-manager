"""scripts/release/kit.sh with throwaway keychains, fake certificates and stand-in tools.

Every keychain here is a temporary file; the user's keychain search list is put back after each
one is created (security create-keychain may add it) and at the end. Nothing touches the login
keychain, Apple's notary service or the real release folder.
"""

from pathlib import Path
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
KIT = ROOT / "scripts/release/kit.sh"
OPENSSL = "/opt/homebrew/opt/openssl@3/bin/openssl"
PASSPHRASE = "correct horse battery staple"
TEAM = "6ZFGXDJSXR"
KEYCHAIN_PASSWORD = "throwaway-keychain"
ISSUER = "11111111-2222-3333-4444-555555555555"


def run(arguments, **options):
    return subprocess.run(arguments, capture_output=True, text=True, **options)


def missing_tools():
    if sys.platform != "darwin":
        return "macOS only"
    for tool in ("hdiutil", "security", "xcrun"):
        if shutil.which(tool) is None:
            return f"{tool} is missing"
    if not os.access(OPENSSL, os.X_OK):
        return "OpenSSL 3 is missing"
    if run(["xcrun", "--find", "swiftc"]).returncode != 0:
        return "swiftc is missing"
    return None


def search_list():
    output = run(["security", "list-keychains", "-d", "user"]).stdout
    return [line.strip().strip('"') for line in output.splitlines() if line.strip()]


@unittest.skipIf(missing_tools(), missing_tools() or "")
class Kit(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        base = ROOT / "target/kit-tests"
        base.mkdir(parents=True, exist_ok=True)
        cls.folder = Path(tempfile.mkdtemp(dir=base))
        # A short temporary folder: kit.sh mounts the image under it.
        cls.tmp = Path(tempfile.mkdtemp(prefix="cmkt.", dir="/private/tmp"))
        cls.saved_list = search_list()
        cls.keychains = []
        try:
            cls.prepare()
        except BaseException:
            cls.tearDownClass()
            raise

    @classmethod
    def tearDownClass(cls):
        for keychain in cls.keychains:
            run(["security", "delete-keychain", str(keychain)])
        cls.restore_list()
        shutil.rmtree(cls.folder, ignore_errors=True)
        shutil.rmtree(cls.tmp, ignore_errors=True)

    @classmethod
    def restore_list(cls):
        if search_list() != cls.saved_list:
            subprocess.run(["security", "list-keychains", "-d", "user", "-s", *cls.saved_list], check=True)

    @classmethod
    def keychain(cls, name, identities=()):
        path = cls.folder / f"{name}.keychain-db"
        subprocess.run(["security", "create-keychain", "-p", KEYCHAIN_PASSWORD, str(path)],
                       check=True, capture_output=True)
        cls.keychains.append(path)
        cls.restore_list()
        subprocess.run(["security", "unlock-keychain", "-p", KEYCHAIN_PASSWORD, str(path)], check=True)
        subprocess.run(["security", "set-keychain-settings", str(path)], check=True)
        for p12 in identities:
            subprocess.run(["security", "import", str(p12), "-k", str(path), "-P", "fake", "-A"],
                           check=True, capture_output=True)
        if identities:
            # Lets the export run without a dialog; only for this throwaway keychain.
            subprocess.run(["security", "set-key-partition-list", "-S", "apple-tool:,apple:,unsigned:",
                            "-s", "-k", KEYCHAIN_PASSWORD, str(path)], check=True, capture_output=True)
        return path

    @classmethod
    def fake_identity(cls, name):
        folder = cls.folder / f"identity-{name}"
        folder.mkdir()
        config = folder / "req.cnf"
        config.write_text(f"""[req]
distinguished_name=dn
prompt=no
x509_extensions=v3
[dn]
CN=Developer ID Application: {name} ({TEAM})
OU={TEAM}
O={name}
C=US
[v3]
basicConstraints=critical,CA:false
keyUsage=critical,digitalSignature
extendedKeyUsage=critical,codeSigning
""")
        subprocess.run([OPENSSL, "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", str(folder / "key.pem"),
                        "-out", str(folder / "cert.pem"), "-days", "30", "-config", str(config)],
                       check=True, capture_output=True)
        subprocess.run([OPENSSL, "pkcs12", "-export", "-legacy", "-inkey", str(folder / "key.pem"),
                        "-in", str(folder / "cert.pem"), "-out", str(folder / "identity.p12"),
                        "-passout", "pass:fake"], check=True, capture_output=True)
        der = subprocess.run([OPENSSL, "x509", "-in", str(folder / "cert.pem"), "-outform", "DER"],
                             check=True, capture_output=True).stdout
        return folder / "identity.p12", hashlib.sha1(der).hexdigest()

    @classmethod
    def release_home(cls, name):
        home = cls.folder / name
        for part in ("updates", "windows", "notary"):
            (home / part).mkdir(parents=True)
        for key in ("updates/release-private.pem", "windows/release-private.pem"):
            subprocess.run([OPENSSL, "genpkey", "-algorithm", "ed25519", "-out", str(home / key)],
                           check=True, capture_output=True)
        subprocess.run([OPENSSL, "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-out", str(home / "notary/AuthKey_ABCDE12345.p8")], check=True, capture_output=True)
        (home / "notary/notary.json").write_text(json.dumps({"keyId": "ABCDE12345", "issuerId": ISSUER}) + "\n")
        for path in home.rglob("*"):
            path.chmod(0o700 if path.is_dir() else 0o600)
        return home

    @classmethod
    def prepare(cls):
        cls.p12, cls.sha1 = cls.fake_identity("Test")
        cls.source_keychain = cls.keychain("source", [cls.p12])
        cls.source_home = cls.release_home("home-source")
        stubs = cls.folder / "stubs"
        stubs.mkdir()
        cls.notary_log = stubs / "notarytool.log"
        cls.release_log = stubs / "release.log"
        (stubs / "notarytool").write_text(f'#!/bin/bash\nprintf "%s\\n" "$*" >>"{cls.notary_log}"\n')
        (stubs / "release.sh").write_text(
            f'#!/bin/bash\nprintf "%s\\n" "$*" >>"{cls.release_log}"\necho "missing: just" >&2\nexit 1\n')
        for stub in stubs.iterdir():
            stub.chmod(0o755)
        cls.stubs = stubs
        cls.kit_file = cls.folder / "kit.dmg"
        cls.exported = cls.kit("export", str(cls.kit_file), keychain=cls.source_keychain,
                               home=cls.source_home)

    @classmethod
    def kit(cls, *arguments, keychain, home, passphrase=PASSPHRASE):
        environment = {key: value for key, value in os.environ.items() if not key.startswith("CM_")}
        environment.update({
            "TMPDIR": str(cls.tmp), "CM_KIT_KEYCHAIN": str(keychain), "CM_KIT_RELEASE_HOME": str(home),
            "CM_KIT_NOTARYTOOL": str(cls.stubs / "notarytool"),
            "CM_KIT_RELEASE_SH": str(cls.stubs / "release.sh"),
        })
        return run(["bash", str(KIT), *arguments], input=passphrase + "\n", env=environment)

    def identities(self, keychain):
        return run(["security", "find-identity", "-p", "codesigning", str(keychain)]).stdout.lower()

    def mounted(self):
        return str(self.kit_file) in run(["hdiutil", "info"]).stdout

    def secrets(self, home):
        return [path.read_bytes() for path in sorted(home.rglob("*")) if path.is_file()]

    def test_export_writes_an_encrypted_image_that_shows_no_secret(self):
        result = self.exported
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(stat.S_IMODE(self.kit_file.stat().st_mode), 0o600)
        self.assertNotIn(PASSPHRASE, result.stdout + result.stderr)
        self.assertIn(self.sha1, result.stderr)
        image = self.kit_file.read_bytes()
        self.assertNotIn(PASSPHRASE.encode(), image)
        self.assertNotIn(b"PRIVATE KEY", image)
        for secret in self.secrets(self.source_home):
            self.assertNotIn(secret, image)
        self.assertFalse(self.mounted())
        self.assertEqual(list(self.tmp.iterdir()), [])

    def test_the_inventory_lists_files_and_holds_no_secret(self):
        mount = Path(tempfile.mkdtemp(prefix="cmkt-m.", dir="/private/tmp"))
        try:
            subprocess.run(["hdiutil", "attach", "-quiet", "-stdinpass", "-nobrowse", "-readonly",
                            "-noautoopen", "-mountpoint", str(mount), str(self.kit_file)],
                           input=(PASSPHRASE + "\0").encode(), check=True, capture_output=True)
            try:
                text = (mount / "kit.json").read_text()
                kit = json.loads(text)
                listed = {item["path"] for item in kit["files"]}
                modes = {str(path.relative_to(mount)): stat.S_IMODE(path.stat().st_mode)
                         for path in mount.rglob("*") if path.is_file()}
            finally:
                subprocess.run(["hdiutil", "detach", "-quiet", str(mount)], check=True)
        finally:
            mount.rmdir()
        self.assertNotIn("PRIVATE KEY", text)
        self.assertNotIn(PASSPHRASE, text)
        self.assertEqual(kit["team"], TEAM)
        self.assertEqual(kit["identity"]["sha1"], self.sha1)
        self.assertEqual(kit["notary"], {"keyId": "ABCDE12345", "issuerId": ISSUER})
        self.assertEqual(listed, {"identity.p12", "identity.cer", "release/updates/release-private.pem",
                                  "release/windows/release-private.pem",
                                  "release/notary/AuthKey_ABCDE12345.p8", "release/notary/notary.json"})
        self.assertTrue(all(mode == 0o600 for path, mode in modes.items() if path != "kit.json"), modes)

    def test_import_installs_the_identity_the_release_files_and_the_notary_profile(self):
        keychain = self.keychain("target")
        home = self.folder / "home-target"
        self.notary_log.unlink(missing_ok=True)
        self.release_log.unlink(missing_ok=True)
        result = self.kit("import", str(self.kit_file), keychain=keychain, home=home)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn(self.sha1, self.identities(keychain))
        self.assertNotIn(PASSPHRASE, result.stdout + result.stderr)
        for path in self.source_home.rglob("*"):
            copy = home / path.relative_to(self.source_home)
            if path.is_file():
                self.assertEqual(copy.read_bytes(), path.read_bytes())
                self.assertEqual(stat.S_IMODE(copy.stat().st_mode), 0o600)
            else:
                self.assertEqual(stat.S_IMODE(copy.stat().st_mode), 0o700)
        self.assertEqual(stat.S_IMODE(home.stat().st_mode), 0o700)
        notary = self.notary_log.read_text()
        self.assertIn(f"store-credentials claude-manager-notary --key {home}/notary/AuthKey_ABCDE12345.p8 "
                      f"--key-id ABCDE12345 --issuer {ISSUER}", notary)
        self.assertNotIn(PASSPHRASE, notary)
        # The release check found something missing; the import itself still succeeded.
        self.assertEqual(self.release_log.read_text(), "--check --platform macos\n")
        self.assertIn("missing: just", result.stderr)
        self.assertFalse(self.mounted())
        self.assertEqual(list(self.tmp.iterdir()), [])

    def test_a_wrong_passphrase_changes_nothing(self):
        keychain = self.keychain("wrong")
        home = self.folder / "home-wrong"
        result = self.kit("import", str(self.kit_file), keychain=keychain, home=home,
                          passphrase="not the passphrase at all")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("wrong passphrase", result.stderr)
        self.assertFalse(home.exists())
        self.assertNotIn(self.sha1, self.identities(keychain))
        self.assertFalse(self.mounted())

    def test_a_different_file_already_there_stops_the_import_before_anything_changes(self):
        keychain = self.keychain("conflict")
        home = self.folder / "home-conflict"
        (home / "updates").mkdir(parents=True)
        mine = home / "updates/release-private.pem"
        mine.write_text("someone else's key\n")
        result = self.kit("import", str(self.kit_file), keychain=keychain, home=home)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already exists with other contents", result.stderr)
        self.assertEqual(mine.read_text(), "someone else's key\n")
        self.assertFalse((home / "windows").exists())
        self.assertNotIn(self.sha1, self.identities(keychain))
        self.assertFalse(self.mounted())

    def test_export_never_replaces_a_file(self):
        out = self.folder / "taken.dmg"
        out.write_text("keep me")
        result = self.kit("export", str(out), keychain=self.source_keychain, home=self.source_home)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already exists", result.stderr)
        self.assertEqual(out.read_text(), "keep me")

    def test_a_short_passphrase_is_refused(self):
        out = self.folder / "short.dmg"
        result = self.kit("export", str(out), keychain=self.source_keychain, home=self.source_home,
                          passphrase="too short")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("at least 12 characters", result.stderr)
        self.assertFalse(out.exists())

    def test_the_passphrase_is_never_an_argument(self):
        out = self.folder / "argument.dmg"
        result = self.kit("export", str(out), "--passphrase", PASSPHRASE, keychain=self.source_keychain,
                          home=self.source_home)
        self.assertEqual(result.returncode, 2)
        self.assertFalse(out.exists())

    def test_two_identities_of_the_team_need_one_chosen(self):
        second, second_sha1 = self.fake_identity("Renewed")
        keychain = self.keychain("two", [self.p12, second])
        out = self.folder / "two.dmg"
        result = self.kit("export", str(out), keychain=keychain, home=self.source_home)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("--identity", result.stderr)
        self.assertIn(second_sha1, result.stderr)
        self.assertFalse(out.exists())
        result = self.kit("export", str(out), "--identity", "0" * 40, keychain=keychain, home=self.source_home)
        self.assertNotEqual(result.returncode, 0)
        self.assertFalse(out.exists())

    def test_export_takes_the_notary_key_from_where_it_was_downloaded(self):
        home = self.folder / "home-no-notary"
        shutil.copytree(self.source_home, home)
        shutil.rmtree(home / "notary")
        downloaded = self.folder / "Documents-AuthKey_QWERT12345.p8"
        subprocess.run([OPENSSL, "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-out", str(downloaded)], check=True, capture_output=True)
        out = self.folder / "notary-key.dmg"
        result = self.kit("export", str(out), "--notary-key", str(downloaded), "--key-id", "QWERT12345",
                          "--issuer", ISSUER, keychain=self.source_keychain, home=home)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse((home / "notary").exists())
        mount = Path(tempfile.mkdtemp(prefix="cmkt-n.", dir="/private/tmp"))
        try:
            subprocess.run(["hdiutil", "attach", "-quiet", "-stdinpass", "-nobrowse", "-readonly",
                            "-noautoopen", "-mountpoint", str(mount), str(out)],
                           input=(PASSPHRASE + "\0").encode(), check=True, capture_output=True)
            try:
                kit = json.loads((mount / "kit.json").read_text())
                key = (mount / "release/notary/AuthKey_QWERT12345.p8").read_bytes()
                mode = stat.S_IMODE((mount / "release/notary/AuthKey_QWERT12345.p8").stat().st_mode)
            finally:
                subprocess.run(["hdiutil", "detach", "-quiet", str(mount)], check=True)
        finally:
            mount.rmdir()
        self.assertEqual(kit["notary"], {"keyId": "QWERT12345", "issuerId": ISSUER})
        self.assertEqual(key, downloaded.read_bytes())
        self.assertEqual(mode, 0o600)
        # A release folder that already has one is not given a second.
        again = self.kit("export", str(self.folder / "two-keys.dmg"), "--notary-key", str(downloaded),
                         "--key-id", "QWERT12345", "--issuer", ISSUER, keychain=self.source_keychain,
                         home=self.source_home)
        self.assertNotEqual(again.returncode, 0)
        self.assertIn("leave out --notary-key", again.stderr)
        self.assertFalse((self.folder / "two-keys.dmg").exists())

    def test_notary_installs_the_key_privately_and_stores_the_profile(self):
        home = self.folder / "home-notary"
        downloaded = self.folder / "AuthKey_ZYXWV98765.p8"
        subprocess.run([OPENSSL, "genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256",
                        "-out", str(downloaded)], check=True, capture_output=True)
        self.notary_log.unlink(missing_ok=True)
        result = self.kit("notary", str(downloaded), "--key-id", "ZYXWV98765", "--issuer", ISSUER,
                          keychain=self.source_keychain, home=home, passphrase="")
        self.assertEqual(result.returncode, 0, result.stderr)
        key = home / "notary/AuthKey_ZYXWV98765.p8"
        self.assertEqual(key.read_bytes(), downloaded.read_bytes())
        self.assertEqual(stat.S_IMODE(key.stat().st_mode), 0o600)
        self.assertEqual(stat.S_IMODE((home / "notary").stat().st_mode), 0o700)
        self.assertEqual(json.loads((home / "notary/notary.json").read_text()),
                         {"keyId": "ZYXWV98765", "issuerId": ISSUER})
        self.assertIn(f"store-credentials claude-manager-notary --key {key} --key-id ZYXWV98765", self.notary_log.read_text())
        self.assertNotIn("PRIVATE KEY", result.stdout + result.stderr)
        bad = self.kit("notary", str(downloaded), "--key-id", "short", "--issuer", ISSUER,
                       keychain=self.source_keychain, home=home, passphrase="")
        self.assertNotEqual(bad.returncode, 0)
        junk = self.folder / "AuthKey_JUNK000000.p8"
        junk.write_text("not a key\n")
        bad = self.kit("notary", str(junk), "--key-id", "JUNK000000", "--issuer", ISSUER,
                       keychain=self.source_keychain, home=home, passphrase="")
        self.assertIn("is not an App Store Connect API key", bad.stderr)
        self.assertFalse((home / "notary/AuthKey_JUNK000000.p8").exists())

    def test_check_lists_what_this_mac_misses(self):
        keychain = self.keychain("empty")
        result = self.kit("check", keychain=keychain, home=self.folder / "home-none", passphrase="")
        self.assertEqual(result.returncode, 1)
        self.assertIn(f"missing: a Developer ID Application identity of team {TEAM}", result.stderr)
        self.assertIn("release-private.pem", result.stderr)
        self.assertIn("missing: just", result.stderr)
        self.assertIn("note: no notarization key", result.stderr)
        self.assertNotIn("missing: " + str(self.folder / "home-none/notary"), result.stderr)


if __name__ == "__main__":
    unittest.main()
