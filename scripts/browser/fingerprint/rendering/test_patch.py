"""Offline source-contract tests; these do not compile or launch Chromium."""

import importlib.util
from pathlib import Path
import subprocess
import sys
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SOURCE = ROOT / "target/browser-engine/macos-arm64/src"
SPEC = importlib.util.spec_from_file_location("rendering_patch", HERE / "patch.py")
PATCH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PATCH)
sys.path.insert(0, str(HERE.parent.parent))
from fingerprint import build_edits
from fingerprint.rendering import windows_patch as WINDOWS


class RenderingPatchTest(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.originals = {path: subprocess.check_output(
            ["git", "show", "HEAD:" + path], cwd=SOURCE, text=True)
            for path in PATCH.PATHS}

    def transformed(self, path):
        return PATCH.apply(path, self.originals[path])

    def test_all_pinned_anchors_apply_once_and_refuse_reapplication(self):
        self.assertEqual(set(PATCH.PATHS), set(PATCH.MARKERS))
        for path in PATCH.PATHS:
            with self.subTest(path=path):
                result = self.transformed(path)
                if path in PATCH.PATHS[-2:]:
                    # Restored upstream; a reintroduced guard is refused.
                    self.assertEqual(result, self.originals[path])
                    result += "\n  (void)CurrentAccountFingerprint();\n"
                else:
                    self.assertIn(PATCH.MARKERS[path], result)
                with self.assertRaises(ValueError):
                    PATCH.apply(path, result)

    def test_new_files_have_unique_owned_destinations(self):
        self.assertEqual(len(PATCH.ADDITIONS), 14)
        for destination, source in PATCH.ADDITIONS.items():
            self.assertTrue(source.is_relative_to(HERE))
            self.assertTrue(source.is_file())
            self.assertTrue(destination.startswith("third_party/blink/renderer/"))

    def test_fonts_are_filtered_before_creating_a_typeface(self):
        result = self.transformed(PATCH.FONTS + "mac/font_platform_data_mac.mm")
        check = result.index("!AccountTrustedSystemFont(ct_font")
        self.assertLess(check, result.index("SkMakeTypefaceFromCTFont(ct_font)"))
        protection = (HERE / "account_font_source_mac.mm").read_text()
        self.assertIn("!S_ISREG(info.st_mode)", protection)
        self.assertIn("!S_ISDIR(info.st_mode)", protection)
        self.assertIn("owner == 0", protection)
        self.assertIn("(info.st_mode & 0022) != 0", protection)
        self.assertIn("asset.st_uid == geteuid()", protection)
        self.assertNotIn("getpwnam_r", protection)
        self.assertIn("lstat(", protection)

    def test_managed_assets_are_only_enabled_in_the_fallback_call(self):
        result = self.transformed(PATCH.FONTS + "mac/font_cache_mac.mm")
        self.assertEqual(result.count("allow_account_asset_fallback=*/true"), 1)
        definition = self.transformed(PATCH.FONTS + "mac/font_platform_data_mac.h")
        self.assertIn("bool allow_account_asset_fallback = false", definition)

    def test_reserved_cjk_ui_font_uses_only_its_exact_protected_canonical_path(self):
        factory = (HERE / "account_font_source_mac.mm").read_text()
        policy = (HERE / "account_font_policy.cc").read_text()
        self.assertIn("if (filename == kAccountReservedCjkFontAlias)", factory)
        self.assertEqual(factory.count("base::MakeAbsoluteFilePath("), 1)
        self.assertIn("canonical.value() != kAccountReservedCjkFontPath", factory)
        self.assertIn("filename = canonical.value();", factory)
        self.assertLess(factory.index("!AccountAllowsSystemFontPath(filename"),
                        factory.index("base::MakeAbsoluteFilePath("))
        self.assertLess(factory.index("canonical.value() !="),
                        factory.index("return ProtectedFontPath(filename)"))
        self.assertIn("if (allow_asset_fallback &&", policy)
        self.assertIn("path == kAccountReservedCjkFontAlias", policy)
        self.assertIn("path == kAccountReservedCjkFontPath", policy)
        self.assertNotIn('path.starts_with("/System/Library/PrivateFrameworks', policy)

    def test_coretext_link_is_mac_only_and_scoped_to_the_native_policy_tests(self):
        source = '''test("cm_account_fingerprint_unittests") {
  sources = [
    "account_fingerprint_test.cc",
  ]
  deps = [
    "//testing/gtest",
  ]
}
'''
        platform = '    "account_fingerprint.h",\n      "fonts/mac/font_cache_mac.mm",\n'
        result = build_edits.apply(build_edits.PATHS[0], platform + source)
        prefix, _, tests = result.partition('test("cm_account_fingerprint_unittests") {')
        fingerprint, _, rendering = tests.partition('test("cm_account_rendering_unittests") {')
        self.assertNotIn("CoreText.framework", prefix)
        self.assertIn('if (is_mac) {\n    frameworks = [ "CoreText.framework" ]\n  }', fingerprint)
        self.assertEqual(result.count("CoreText.framework"), 1)
        self.assertNotIn("CoreText.framework", rendering)

    def test_font_access_uses_the_same_real_lookup_and_english_name_fields(self):
        path = "third_party/blink/renderer/modules/font_access/font_access.cc"
        result = self.transformed(path)
        self.assertIn("AlternateFontName::kLocalUniqueFace", result)
        self.assertIn("AccountEnglishFontNames(account_font->PlatformData())", result)
        self.assertIn("entry.full_name = std::move(english->full_name)", result)
        self.assertNotIn("entry.full_name = entry.postscript_name", result)
        self.assertLess(result.index("if (!account_font)"),
                        result.index("MakeGarbageCollected<FontMetadata>"))
        blob = (SOURCE / "third_party/blink/renderer/modules/font_access/font_metadata.cc").read_text()
        self.assertIn("FontCache::Get().GetFontData", blob)
        self.assertIn("AlternateFontName::kLocalUniqueFace", blob)

    def test_original_voice_backend_names_are_never_replaced_by_aliases(self):
        result = self.transformed(PATCH.SPEECH + "speech_synthesis_utterance.cc")
        self.assertIn("voice_->BackendName()", result)
        self.assertIn("matching_voice->BackendName()", result)
        self.assertIn("mojom_utterance_to_send->lang = DefaultLanguage()", result)
        self.assertIn("voice_ && !voice_->localService()", result)
        self.assertIn("reject_account_voice()", result)
        voice = self.transformed(PATCH.SPEECH + "speech_synthesis_voice.h")
        self.assertIn("backend_name_.IsNull() ? mojom_voice_->name : backend_name_", voice)

    def test_media_enumeration_changes_only_display_label(self):
        result = self.transformed(PATCH.MEDIA + "media_devices.cc")
        self.assertIn("String::FromUtf8(device_info.device_id), device_label", result)
        self.assertIn("String::FromUtf8(device_info.group_id), device_type", result)
        self.assertNotIn("device_info.device_id =", result)
        self.assertNotIn("device_info.group_id =", result)
        track = self.transformed(PATCH.MEDIA + "media_stream_track_impl.cc")
        self.assertIn("settings.device_id, type", track)
        self.assertIn("component_->GetSourceName()", track)

    def test_shared_engine_geometry_is_not_replaced_by_fake_getters(self):
        self.assertFalse(any("domrect" in path or "svg" in path for path in PATCH.PATHS))
        self.assertFalse(any("canvas2d" in path for path in PATCH.PATHS))

    def test_name_parser_reuses_harfbuzz_and_has_fixed_limits(self):
        source = (HERE / "account_font_names.cc").read_text()
        self.assertIn("hb_ot_name_get_utf8", source)
        self.assertIn("HB_LANGUAGE_INVALID", source)
        self.assertIn("HB_OT_NAME_ID_FONT_FAMILY", source)
        self.assertIn("HB_OT_NAME_ID_FONT_SUBFAMILY", source)
        self.assertIn("HB_OT_NAME_ID_FULL_NAME", source)
        self.assertIn("kMaximumNameBytes = 512", source)
        self.assertIn("kMaximumNameTableBytes = 1024 * 1024", source)

    def test_cached_fonts_are_revalidated_after_configuration(self):
        source = self.transformed(PATCH.FONTS + "font_cache.cc")
        self.assertIn("!AccountTrustedSystemFont(platform_data->CtFont(), false)", source)
        self.assertIn("!AccountTrustedSystemFont(platform_data->CtFont(), true)", source)
        # The selectors are no longer aborting configuration guards.
        for path in PATCH.PATHS[-2:]:
            self.assertNotIn("CurrentAccountFingerprint", self.transformed(path))
        factory = (HERE / "account_font_source_mac.mm").read_text()
        self.assertIn("CurrentAccountFingerprintIfConfigured()", factory)


class WindowsFontRecipeTest(unittest.TestCase):
    MAC_FAMILIES = (
        "american typewriter", "avenir", "avenir next", "avenir next condensed",
        "baskerville", "big caslon", "bradley hand", "brush script mt",
        "chalkboard", "chalkboard se", "chalkduster", "cochin", "copperplate",
        "didot", "futura", "gill sans", "herculanum", "hoefler text", "luminari",
        "marker felt", "noteworthy", "optima", "papyrus", "snell roundhand",
        "trattatello")
    # Append-only: an entry's position chooses its account bit.
    WINDOWS_FAMILIES = (
        "bahnschrift", "candara", "cascadia code", "cascadia mono", "comic sans ms",
        "constantia", "corbel", "franklin gothic medium", "gabriola", "impact",
        "ink free", "palatino linotype", "segoe print", "segoe script", "sitka",
        "sylfaen", "trebuchet ms")

    @classmethod
    def setUpClass(cls):
        cls.original = {}

    def upstream(self, path):
        if path not in self.original:
            self.original[path] = subprocess.check_output(
                ["git", "show", "HEAD:" + path], cwd=SOURCE, text=True)
        return self.original[path]

    def test_mac_font_list_and_policy_source_are_not_touched(self):
        policy = (HERE / "account_font_policy.cc").read_text()
        array = policy[policy.index("kOptionalFamilies = {"):policy.index("};")]
        names = tuple(part.strip().strip('"') for part in array.split("{", 1)[1].replace("\n", " ").split('",') if part.strip())
        self.assertEqual(tuple(name.strip('" ') for name in names), self.MAC_FAMILIES)
        self.assertNotIn("BUILDFLAG(IS_WIN)", policy)
        self.assertEqual(policy.count("0x464e5431"), 1)

    def test_windows_font_list_is_append_only_and_outside_the_mac_layer(self):
        source = (HERE / "account_windows_fonts.cc").read_text()
        array = source[source.index("kOptionalFamilies = std::to_array"):source.index("// DirectWrite exposes")]
        names = tuple(line.strip().strip(',').strip('"') for line in array.splitlines() if line.strip().startswith('"'))
        self.assertEqual(names[:len(self.WINDOWS_FAMILIES)], self.WINDOWS_FAMILIES)
        sys.path.insert(0, str(HERE.parent.parent))
        import product_layers
        mac = product_layers.additions(product_layers.MACOS)
        windows = product_layers.additions(product_layers.WINDOWS)
        for destination in WINDOWS.ADDITIONS:
            self.assertNotIn(destination, mac)
            self.assertIn(destination, windows)
        self.assertNotIn(WINDOWS, product_layers.recipes(product_layers.MACOS))
        self.assertIn(WINDOWS, product_layers.recipes(product_layers.WINDOWS))

    def test_required_and_sole_script_families_are_never_masked(self):
        for family in ("arial", "times new roman", "courier new", "segoe ui", "segoe ui emoji",
                       "segoe ui symbol", "microsoft jhenghei", "microsoft yahei", "malgun gothic",
                       "ms gothic", "simsun", "tahoma", "verdana", "consolas", "georgia", "calibri",
                       "cambria", "nirmala ui", "ebrima", "gadugi", "myanmar text", "javanese text",
                       "mongolian baiti", "microsoft himalaya", "mv boli", "microsoft yi baiti"):
            self.assertNotIn(family, self.WINDOWS_FAMILIES)

    def test_renderer_policy_dispatches_only_under_the_windows_buildflag(self):
        output = WINDOWS.apply(PATCH.FONTS + "account_font_policy.cc",
                               (HERE / "account_font_policy.cc").read_text())
        self.assertLess(output.index("#if BUILDFLAG(IS_WIN)\n\nbool AccountAllowsSystemFontFamily"),
                        output.index("#else\n\nnamespace {"))
        self.assertLess(output.index("kOptionalFamilies"), output.index("#endif  // BUILDFLAG(IS_WIN)"))
        self.assertIn("kAccountWindowsFontDomain", output)
        test = WINDOWS.apply(PATCH.FONTS + "account_font_policy_test.cc",
                             (HERE / "account_font_policy_test.cc").read_text())
        self.assertIn("#if !BUILDFLAG(IS_WIN)\nnamespace blink {", test)

    def test_browser_mask_covers_direct_match_but_not_glyph_fallback(self):
        output = WINDOWS.apply(WINDOWS.SERVICE, self.upstream(WINDOWS.SERVICE))
        direct = output[output.index("FontDataServiceImpl::MatchFamily("):
                        output.index("void FontDataServiceImpl::MatchFamilyNameCharacter(")]
        self.assertIn("blink::ManagedWindowsFontFamilyAllowed(family_name)", direct)
        self.assertIn("ManagedFamilyAllowed(*result.typeface)", direct)
        self.assertIn("ManagedSourceAllowed(*result.typeface)", direct)
        fallback = output[output.index("void FontDataServiceImpl::MatchFamilyNameCharacter("):
                          output.index("void FontDataServiceImpl::GetAllFamilyNames(")]
        self.assertIn('blink::ManagedWindowsFontFamilyAllowed(family_name) ? family_name.c_str()', fallback)
        self.assertIn("ManagedSourceAllowed(*typeface)", fallback)
        self.assertNotIn("ManagedFamilyAllowed(*typeface)", fallback)
        result = output[output.index("FontDataServiceImpl::CreateMatchFamilyNameResult("):
                        output.index("void FontDataServiceImpl::MatchLocalFont(")]
        self.assertLess(result.index("ManagedSourceAllowed(*typeface)"), result.index("GetFileHandle(*typeface)"))
        local = output[output.index("void FontDataServiceImpl::MatchLocalFont("):]
        self.assertLess(local.index("ManagedWindowsFontsEnabled"), local.index("local_font_matcher_"))
        build = WINDOWS.apply(WINDOWS.SERVICE_BUILD, self.upstream(WINDOWS.SERVICE_BUILD))
        self.assertIn('"//third_party/blink/public/common"', build)

    def test_local_font_and_enumeration_filter_family_and_source(self):
        proxy = WINDOWS.apply(WINDOWS.PROXY, self.upstream(WINDOWS.PROXY))
        unique = proxy[proxy.index("void DWriteFontProxyImpl::MatchUniqueFont("):]
        self.assertLess(unique.index("FirstManagedFont(filtered_set.Get())"),
                        unique.index("GetFontFaceReference(selected_font, &first_font)"))
        self.assertEqual(proxy.count("if (blink::ManagedWindowsFontsEnabled()) {"), 6)
        enumeration = WINDOWS.apply(WINDOWS.ENUMERATION, self.upstream(WINDOWS.ENUMERATION))
        self.assertIn("ManagedWindowsFontFamilyAllowed(*family_name)", enumeration)
        self.assertIn("ManagedWindowsFontFileAllowed(base::FilePath(path))", enumeration)

    def test_renderer_keeps_glyph_fallback_when_family_lookup_is_masked(self):
        path = WINDOWS.FONTS + "win/font_cache_skia_win.cc"
        output = WINDOWS.apply(path, self.upstream(path))
        fallback = output[output.index("FontCache::GetDWriteFallbackFamily("):]
        self.assertLess(fallback.index("GetFontPlatformData(fallback_updated_font_description"),
                        fallback.index("CreateFontPlatformDataForCharacter("))
        cache = WINDOWS.apply(PATCH.FONTS + "font_cache.cc",
                              PATCH.apply(PATCH.FONTS + "font_cache.cc", self.upstream(PATCH.FONTS + "font_cache.cc")))
        self.assertIn("AccountAllowsSystemFontFamily(", cache)
        self.assertLess(cache.index("#if BUILDFLAG(IS_WIN)\n  // Direct matches"),
                        cache.index("#if BUILDFLAG(IS_MAC)\n  if (platform_data"))

    def test_managed_state_comes_from_the_private_configuration_only(self):
        output = WINDOWS.apply(WINDOWS.MODE, """#include "third_party/blink/public/common/fingerprinting/account_profile_seed.h"
  blink::ConfigureAccountMediaProfile(GetState().configuration->seed);
""")
        self.assertIn("blink::ConfigureManagedWindowsFonts(GetState().configuration->seed);", output)
        self.assertIn("#if BUILDFLAG(IS_WIN)", output)

    def test_path_policy_uses_the_system_directory_and_final_path(self):
        source = (HERE / "account_windows_fonts.cc").read_text()
        self.assertIn("GetSystemWindowsDirectoryW", source)
        self.assertNotIn("getenv", source)
        self.assertNotIn("GetEnvironmentVariable", source)
        self.assertIn("GetFinalPathNameByHandleW", source)
        self.assertIn("FILE_FLAG_OPEN_REPARSE_POINT", source)
        self.assertIn("IO_REPARSE_TAG_WOF", source)


if __name__ == "__main__":
    unittest.main()
