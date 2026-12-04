"""Exercise the exact managed preflight and overlapping-layer boundaries."""
import hashlib
import sys
from pathlib import Path
import unittest
from types import SimpleNamespace
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE.parent), str(HERE.parent / "build")]
import product_layers
import refresh_product
from profile_crypto import patch as mac_recipe
from profile_crypto import windows_patch
from refresh_history import audit_layers
import recipe_patch


class ProfileLayerSafety(unittest.TestCase):
    def test_formatter_cannot_silently_discard_a_nonempty_source(self):
        with mock.patch.object(recipe_patch.subprocess, "run", return_value=SimpleNamespace(stdout=b"")):
            with self.assertRaisesRegex(ValueError, "discarded"):
                recipe_patch.format_text("unused", HERE, "owned.h", "class Owned {};\n")

    def test_ignored_third_party_header_preserves_the_reviewed_edits(self):
        path = "third_party/leveldatabase/src/db/log_reader.h"
        recipe = SimpleNamespace(PATHS=(path,), PRESERVE_FORMATTING=(path,),
                                 apply=lambda _path, text: text.replace("class Reader", "class LEVELDB_EXPORT Reader"))
        with mock.patch.object(recipe_patch, "format_text", side_effect=AssertionError("must preserve")):
            output = recipe_patch.render({}, (recipe,), {path: "class Reader {};\n"}, HERE, tool="unused")
        self.assertEqual(output[path], "class LEVELDB_EXPORT Reader {};\n")

    def test_rebases_only_the_two_reviewed_spawn_inputs(self):
        mode = "chrome/common/cm_browser_mode.cc"
        delegate = "chrome/app/chrome_main_delegate.cc"
        entry = "chrome/common/cm_profile_crypto_entry.cc"
        product = {mode: "new mode", delegate: "new delegate", entry: "new entry"}
        prior = {mode: "old mode", delegate: "old delegate"}
        with mock.patch.object(refresh_product.product_layers, "additions", return_value={}), \
             mock.patch.object(refresh_product.product_layers, "recipes", return_value=()), \
             mock.patch.object(refresh_product, "render", side_effect=[product, {mode: "spawn", delegate: "spawn"}]):
            target = type("Target", (), {"platform": "macos-arm64", "source": HERE})()
            _, rebased, _ = refresh_product.recompose(target, {}, prior)
        self.assertEqual(rebased, {mode: "new mode", delegate: "new delegate"})

    def test_rejects_an_unreviewed_third_spawn_overlap(self):
        product = {"chrome/common/cm_browser_mode.cc": "mode", "unexpected.cc": "extra"}
        target = type("Target", (), {"platform": "macos-arm64", "source": HERE})()
        with mock.patch.object(refresh_product.product_layers, "additions", return_value={}), \
             mock.patch.object(refresh_product.product_layers, "recipes", return_value=()), \
             mock.patch.object(refresh_product, "render", return_value=product):
            with self.assertRaisesRegex(ValueError, "overlap"):
                refresh_product.recompose(target, {}, product)

    def test_history_checks_delegate_as_well_as_mode(self):
        originals = {"chrome/common/cm_browser_mode.cc": "mode", "chrome/app/chrome_main_delegate.cc": "delegate"}
        product = {"outputs": {p: hashlib.sha256(v.encode()).hexdigest() for p, v in originals.items()}}
        audit_layers(product, originals, originals, product["outputs"])
        altered = dict(originals)
        altered["chrome/app/chrome_main_delegate.cc"] = "other"
        with self.assertRaisesRegex(ValueError, "baseline"):
            audit_layers(product, altered, altered, product["outputs"])


class WindowsAccountRecipe(unittest.TestCase):
    def transformed(self, name):
        return windows_patch.apply("chrome/common/" + name, (HERE / name).read_text())

    def test_additions_are_platform_exclusive_and_exist(self):
        mac = product_layers.additions(product_layers.MACOS)
        windows = product_layers.additions(product_layers.WINDOWS)
        for path, source in windows_patch.ADDITIONS.items():
            self.assertTrue(source.is_file(), source)
            self.assertIn(path, windows)
            self.assertNotIn(path, mac)
        for path in windows_patch.EXCLUDED:
            self.assertIn(path, mac)
            self.assertNotIn(path, windows)
        self.assertIn("chrome/common/cm_profile_crypto_windows_unittest.cc", windows)
        self.assertIn("chrome/common/cm_profile_crypto_keychain_unittest.mm", mac)

    def test_mac_layer_never_selects_a_windows_recipe(self):
        recipes = product_layers.recipes(product_layers.MACOS)
        self.assertIn(mac_recipe, recipes)
        self.assertNotIn(windows_patch, recipes)
        self.assertIn(windows_patch, product_layers.recipes(product_layers.WINDOWS))

    def test_windows_never_builds_the_keychain_or_posix_sources(self):
        source = """  sources = [
    "cm_browser_config.cc",
  ]
    libs = [ "wintrust.lib", "mincore.lib" ]
    "//base:base_static",
test("cm_browser_bootstrap_unittests") {
  sources = [
    "cm_browser_config.cc",
    "cm_browser_config_test.cc",
  ]
  deps = [
  ]
}
"""
        output = windows_patch.apply("chrome/common/BUILD.gn", source)
        for removed in ("keychain", '"cm_profile_crypto_io.cc"', '"cm_profile_crypto_readonly_sql.cc"',
                        "guard_unittest", ".mm"):
            self.assertNotIn(removed, output)
        for added in ('"cm_profile_crypto_io_win.cc"', '"cm_profile_crypto_dpapi_win.cc"',
                      '"cm_profile_crypto_readonly_sql_win.cc"', '"cm_profile_crypto_windows_unittest.cc"',
                      '"crypt32.lib"', '"advapi32.lib"'):
            self.assertIn(added, output)

    def test_every_portable_source_has_its_windows_transform(self):
        for path in windows_patch.PORTABLE:
            with self.subTest(path=path):
                output = windows_patch.apply(path, (HERE / Path(path).name).read_text())
                self.assertNotIn(".value().c_str()", output.replace("alias.value().c_str()", "")
                                 .replace("file.value().c_str()", ""))
                self.assertNotIn("SHOW_SYM_LINKS", output)

    def test_account_key_profile_skips_only_the_machine_key(self):
        output = windows_patch.apply(windows_patch.MAIN, """  // Initialize the OSCrypt.
  bool os_crypt_init = os_crypt_async::Init(local_state);
  // TODO(crbug.com/574803658): CHECK-exclusion: Convert to a CHECK once we are
  // confident it won't be triggered.
  DCHECK(os_crypt_init);
""")
        self.assertLess(output.index("ProfileEncryptionVersion() != 1"), output.index("os_crypt_async::Init"))
        self.assertIn("!cm_browser::IsManaged()", output)

    def test_copy_drops_the_machine_key_and_refuses_app_bound_values(self):
        files = self.transformed("cm_profile_crypto_files.cc")
        self.assertIn('dict->Remove("os_crypt")', files)
        self.assertNotIn("FLAG_NO_FOLLOW", files)
        for name, marker in (("cm_profile_crypto_sql.cc", 'cipher.starts_with("v20")'),
                             ("cm_profile_crypto_sql.cc", 'value.starts_with("v20")'),
                             ("cm_profile_crypto_leveldb.cc", 'value.starts_with("v20")'),
                             ("cm_profile_crypto_prefs.cc", 'decoded.starts_with("v20")')):
            output = self.transformed(name)
            self.assertIn(marker, output)
            self.assertIn('"device_bound_data"', output)
        self.assertIn('result.LeaveOut("app_bound_cookie", domain)', self.transformed("cm_profile_crypto_sql.cc"))
        for name in ("cm_profile_crypto_sql.cc", "cm_profile_crypto_leveldb.cc"):
            output = self.transformed(name)
            self.assertNotIn("% 16 == 0", output)
            self.assertIn(windows_patch.GCM_SHAPE, output)

    def test_weak_hash_rejection_stays_on_before_feature_registration(self):
        path = "services/preferences/tracked/pref_hash_calculator.cc"
        source = """  return base::Base64Encode(*encrypted_bytes);
  return base::Base64Encode(*encrypted_bytes);
  if (base::FeatureList::IsEnabled(tracked::kRejectWeakCiphertext) &&
      flags.should_reencrypt) {
"""
        output = windows_patch.apply(path, source)
        self.assertIn("(!base::FeatureList::GetInstance() ||", output)
        self.assertLess(output.index("GetInstance()"), output.index("flags.should_reencrypt"))
        self.assertIn("IsEnabled(tracked::kRejectWeakCiphertext)) &&", output)
        self.assertIn(source.splitlines()[2], mac_recipe.apply(path, source))

    def test_no_elevation_service_or_app_bound_provider_is_used(self):
        for name in ("cm_profile_crypto_dpapi_win.cc", "cm_profile_crypto_io_win.cc",
                     "cm_profile_crypto_readonly_sql_win.cc"):
            source = (HERE / name).read_text()
            for forbidden in ("CoCreateInstance", "elevation", "IElevator", "app_bound", "AppBound", "CreateProcess"):
                self.assertNotIn(forbidden, source)
        self.assertIn("CRYPTPROTECT_UI_FORBIDDEN", (HERE / "cm_profile_crypto_dpapi_win.cc").read_text())

    def test_frozen_daemon_handshake_is_unchanged(self):
        entry = (HERE / "cm_profile_crypto_entry.cc").read_text()
        self.assertIn('"event":"encryption_ready","profile_crypto":1,"profile_rekey":1,"encryption_version":1,"format":1', entry)
        self.assertIn('"rekey_complete"', entry)
        self.assertLess(entry.index("Ready(config.encryption.version)"), entry.index('"rekey_complete"'))

    def test_only_the_root_singleton_lock_is_skipped_on_windows(self):
        io = (HERE / "cm_profile_crypto_io_win.cc").read_text()
        self.assertIn('path.DirName() == root && path.BaseName().value() == L"lockfile"', io)
        self.assertIn("FILE_FLAG_OPEN_REPARSE_POINT", io)
        self.assertIn("nNumberOfLinks != 1", io)
        self.assertEqual(io.count('L"lpacChromeNetworkSandbox"'), 1)
        self.assertNotIn("S-1-15-3", io)


if __name__ == "__main__":
    unittest.main()
