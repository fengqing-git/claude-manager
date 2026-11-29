"""Check the actual pinned source anchors without applying a Chromium patch."""

from pathlib import Path
import hashlib
import json
import os
import sys
import unittest

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from local_services import browser_gate, configuration, patch

LAN_PAGE_MARKER = b'<meta name="cm-lan-access" content="1">'


class RecipeContract(unittest.TestCase):
    def test_every_addition_is_an_ordinary_owned_source(self):
        self.assertGreater(len(patch.ADDITIONS), 0)
        for destination, source in patch.ADDITIONS.items():
            self.assertFalse(source.is_symlink())
            self.assertTrue(source.is_file(), destination)
            self.assertIn(source.parent, (HERE, HERE.parent / "network"))
            self.assertNotIn("..", Path(destination).parts)

    def test_ambiguous_or_repeated_edits_are_refused(self):
        for source in ("missing", "anchor anchor"):
            with self.assertRaises(ValueError):
                patch.once(source, "anchor", "changed")

    def test_lan_page_marker_is_the_one_both_packagers_detect(self):
        self.assertEqual((HERE / "cm_lan_access_page.cc").read_bytes().count(LAN_PAGE_MARKER), 1)
        for packager in ("package_macos.py", "windows-build/core_package.py"):
            self.assertIn(b"LAN_ACCESS_PAGE = b'" + LAN_PAGE_MARKER + b"'",
                          (HERE.parent / packager).read_bytes())
        for destination, source in patch.ADDITIONS.items():
            if source.name != "cm_lan_access_page.cc" and "_test" not in source.stem:
                self.assertNotIn(LAN_PAGE_MARKER, source.read_bytes(), destination)

    def test_lan_page_is_registered_once_on_the_url_loader_path(self):
        source = ('#include "chrome/browser/chrome_content_browser_client.h"\n'
                  "  CreateAndAddChromeThrottlesForNavigation(registry);\n"
                  "  CreateAndAddChromeThrottlesForCommitWithoutUrlLoader(registry);\n"
                  "  std::vector<std::unique_ptr<content::CommitDeferringCondition>> conditions;\n"
                  "  GURL first_party_url = top_frame_origin ? top_frame_origin->GetURL() : GURL();\n")
        result = browser_gate.apply(browser_gate.PATHS[0], source, patch.once)
        loader = result.index("  CreateAndAddChromeThrottlesForNavigation(registry);")
        self.assertEqual(result.count("cm_browser::AddLanAccessNavigationThrottle(registry);"), 1)
        self.assertLess(result.index("cm_browser::AddLanAccessNavigationThrottle"), loader)
        self.assertIn('#include "chrome/browser/cm_lan_access_navigation.h"', result)
        self.assertEqual(result.count("cm_browser::AddLocalServiceNavigationThrottle(registry);"), 2)
        with self.assertRaises(ValueError):
            patch.apply(browser_gate.PATHS[0], result)

    def test_lan_page_sources_are_built_and_tested(self):
        common = configuration.apply("chrome/common/BUILD.gn",
                                     '    "cm_browser_config.h",\n    "cm_browser_config_test.cc",\n',
                                     patch.once)
        self.assertEqual(common.count('"cm_lan_access_page.cc",'), 2)
        self.assertEqual(common.count('"cm_lan_access_page.h",'), 1)
        self.assertLess(common.index('"cm_lan_access_page.h",'), common.index('"cm_browser_config_test.cc",'))
        self.assertGreater(common.index('"cm_lan_access_page_test.cc",'),
                           common.index('"cm_browser_config_test.cc",'))
        browser = configuration.apply("chrome/browser/BUILD.gn", '    "cm_browser_control.h",\n', patch.once)
        for name in ("cm_lan_access_navigation.cc", "cm_lan_access_navigation.h"):
            self.assertEqual(browser.count('"' + name + '",'), 1)
            self.assertIn("chrome/browser/" + name, patch.ADDITIONS)
        for name in ("cm_lan_access_page.h", "cm_lan_access_page.cc", "cm_lan_access_page_test.cc"):
            self.assertIn("chrome/common/" + name, patch.ADDITIONS)

    def test_interface_language_extends_both_configuration_sizes(self):
        config = configuration.apply(
            "chrome/common/cm_browser_config.cc",
            (HERE.parent / "bootstrap/cm_browser_config.cc").read_text(), patch.once)
        self.assertIn("required != 13 && required != 16", config)
        self.assertIn("if (required == 16) {", config)
        self.assertNotIn("object->size() != 13", config)
        self.assertLess(config.index('object->contains("ui_language")'), config.index("required != 13"))
        mode = configuration.apply(
            "chrome/common/cm_browser_mode.cc",
            '#include "chrome/common/cm_browser_mode.h"\n'
            "  return CompleteConfiguration(*GetState().configuration);\n"
            "const std::string& Timezone() {\n", patch.once)
        accessor = mode[mode.index("const std::string& InterfaceLanguage() {"):mode.index("Timezone()")]
        self.assertIn("CHECK(IsManaged());", accessor)
        self.assertIn("return GetState().configuration->ui_language;", accessor)
        self.assertIn("const std::string& InterfaceLanguage();",
                      (HERE.parent / "bootstrap/cm_browser_mode.h").read_text())

    def test_all_pinned_macos_source_anchors(self):
        fixture = os.environ.get("CM_LOCAL_SERVICES_SOURCE_FIXTURE")
        source = Path(fixture) if fixture else HERE.parents[2] / "target/browser-engine/macos-arm64/src"
        if not source.is_dir():
            self.skipTest("the existing pinned source checkout is not available")
        hashes = None
        if fixture:
            hashes = json.loads((source.parent / "input-fixture.json").read_text())["files"]
            self.assertEqual(set(hashes), set(patch.PATHS))
        elif "cm_local_browser_navigation" in (source / "net/url_request/url_request.h").read_text():
            self.skipTest("the source already has this layer; use CM_LOCAL_SERVICES_SOURCE_FIXTURE for its preserved inputs")
        result = {}
        for path in patch.PATHS:
            before = (source / path).read_text()
            if hashes:
                self.assertEqual(hashlib.sha256(before.encode()).hexdigest(), hashes[path])
            result[path] = patch.apply(path, before)
            self.assertNotEqual(before, result[path], path)
            with self.assertRaises(ValueError):
                patch.apply(path, result[path])
        self.assertEqual(len(result), len(patch.PATHS))


if __name__ == "__main__":
    unittest.main()
