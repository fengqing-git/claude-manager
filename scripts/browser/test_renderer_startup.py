"""Offline contracts for renderer startup configuration and Windows elevation.

Chromium is never built or run. Pinned-source checks need CM_PRODUCT_PATCH_SOURCE
(a pristine 158.0.8127.108 checkout); everything else uses fixtures.
"""

import importlib.util
import os
import re
import subprocess
import sys
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE / "build"))
import product_layers
from bootstrap import windows_elevation
from fingerprint import common_profile, startup_configuration, versioned_profile
from fingerprint.rendering import patch as rendering_profile
from fingerprint.screen import patch as screen_profile
from local_services import patch as local_services

MAC, WIN = product_layers.MACOS, product_layers.WINDOWS
FINGERPRINT = HERE / "fingerprint/account_fingerprint.cc"
ACCOUNT = "third_party/blink/renderer/platform/account_fingerprint.cc"

MOJOM_FIXTURE = """module chrome.mojom;

// Configures the renderer.
interface RendererConfiguration {
  SetInitialConfiguration(bool cm_browser_managed);
};
"""
BINDERS_FIXTURE = """// This file exposes services from the browser to child processes.

#include "base/feature_list.h"
#include "chrome/common/chrome_features.h"
#include "mojo/public/cpp/bindings/binder_map.h"

namespace {

void Other() {}

}  // namespace

void ChromeContentBrowserClient::ExposeInterfacesToRenderer(
    service_manager::BinderRegistry* registry,
    blink::AssociatedInterfaceRegistry* associated_registry,
    content::RenderProcessHost* render_process_host) {
  scoped_refptr<base::SingleThreadTaskRunner> ui_task_runner =
      content::GetUIThreadTaskRunner({});
  registry->AddInterface<metrics::mojom::CallStackProfileCollector>(
      base::BindRepeating(&metrics::CallStackProfileCollector::Create));
}
"""
CLIENT_FIXTURE = """#include "chrome/renderer/chrome_content_renderer_client.h"

#include <functional>
#include "third_party/blink/public/platform/web_account_fingerprint.h"

using content::RenderThread;

void ChromeContentRendererClient::RenderThreadStarted() {
  blink::WebAccountFingerprint::RequireConfiguration();
  RenderThread* thread = RenderThread::Get();
  chrome_observer_ = std::make_unique<ChromeRenderThreadObserver>();
}
"""
OBSERVER_FIXTURE = """void ChromeRenderThreadObserver::SetInitialConfiguration() {
  blink::WebAccountFingerprint::Configure(seed, cm_browser_algorithm);
  blink::FontCache::Get().Invalidate();
  cm_fingerprint_configured_ = true;
}
"""
MODE_FIXTURE = """bool Initialize() {
  for (const auto& [name, value] : command->GetSwitches()) {
    if (name != kControl && name != kNetwork && name != "user-data-dir") {
      return false;
    }
  }
  command->AppendSwitch("no-first-run");
  command->AppendSwitch("no-default-browser-check");
  return true;
}
"""


def function(source, signature):
    start = source.index(signature)
    return source[start:source.index("\n}\n", start) + 3]


class RecipeInventoryTests(unittest.TestCase):
    def test_startup_runs_after_the_profile_recipes_it_builds_on(self):
        for platform in (MAC, WIN):
            recipes = product_layers.recipes(platform)
            index = recipes.index(startup_configuration)
            self.assertGreater(index, recipes.index(common_profile))
            self.assertGreater(index, recipes.index(versioned_profile))
            self.assertLess(index, recipes.index(local_services))
            self.assertTrue(set(startup_configuration.PATHS) <= set(product_layers.paths(platform)))

    def test_elevation_is_a_windows_only_recipe(self):
        self.assertIn(windows_elevation, product_layers.recipes(WIN))
        self.assertNotIn(windows_elevation, product_layers.recipes(MAC))
        self.assertEqual(windows_elevation.PATHS, ("chrome/common/cm_browser_mode.cc",))

    def test_retired_guards_stay_in_the_restoration_inventory(self):
        selectors = ("third_party/blink/renderer/core/css/css_font_selector.cc",
                     "third_party/blink/renderer/core/css/offscreen_font_selector.cc")
        self.assertTrue(set(selectors) <= set(rendering_profile.PATHS))
        self.assertIn("third_party/blink/renderer/core/frame/screen.cc", screen_profile.PATHS)


class FingerprintAccessorTests(unittest.TestCase):
    def setUp(self):
        self.source = FINGERPRINT.read_text(encoding="utf-8")

    def test_no_reader_aborts_before_configuration(self):
        self.assertNotIn("CHECK(!state.is_required", self.source)
        current = function(self.source, "const AccountFingerprint* CurrentAccountFingerprint() {")
        self.assertNotIn("CHECK", current)
        self.assertIn("return CurrentLocked(state);", current)
        configured = function(self.source,
                              "const AccountFingerprint* CurrentAccountFingerprintIfConfigured() {")
        self.assertIn("return CurrentAccountFingerprint();", configured)
        locked = function(self.source, "const AccountFingerprint* CurrentLocked(")
        self.assertIn("state.neutral.emplace(kNeutralSeed, kNeutralAlgorithm);", locked)
        self.assertLess(locked.index("if (state.fingerprint)"), locked.index("state.is_required"))

    def test_neutral_profile_is_fixed_public_and_masking(self):
        self.assertIn("constexpr std::array<uint8_t, 32> kNeutralSeed = {};", self.source)
        self.assertIn("constexpr unsigned kNeutralAlgorithm = 1;", self.source)
        # Pointers handed to readers are never invalidated.
        self.assertNotIn(".reset()", self.source)
        self.assertNotIn("neutral =", self.source)

    def test_only_a_second_different_configuration_aborts(self):
        configure = function(self.source, "bool WebAccountFingerprint::Configure(")
        self.assertEqual(configure.count("CHECK("), 1)
        self.assertIn("CHECK(state.seed == seed &&", configure)
        self.assertLess(configure.index("CHECK("), configure.index("return false;"))
        self.assertEqual(configure.count("state.fingerprint.emplace(seed, algorithm_version);"), 1)
        self.assertLess(configure.index("return false;"),
                        configure.index("state.fingerprint.emplace("))
        header = (HERE / "fingerprint/web_account_fingerprint.h").read_text()
        self.assertIn("static bool Configure(", header)

    def test_device_memory_is_neutral_until_the_account_value_arrives(self):
        rendered = common_profile.apply(ACCOUNT, self.source)
        require = function(rendered, "void WebAccountFingerprint::RequireConfiguration() {")
        self.assertIn("ApproximatedDeviceMemory::ConfigureNeutralForAccount();", require)
        configure = function(rendered, "bool WebAccountFingerprint::Configure(")
        self.assertIn("GetHostApproximatedDeviceMemory()", configure)
        self.assertNotIn("GetApproximatedDeviceMemory()", configure)
        self.assertLess(configure.index("return false;"),
                        configure.index("ConfigureForAccount("))
        memory = common_profile.apply(
            "third_party/blink/common/device_memory/approximated_device_memory.cc",
            "// static\nfloat ApproximatedDeviceMemory::approximated_device_memory_gb_ = 0.0;\n"
            "// static\nvoid ApproximatedDeviceMemory::CalculateAndSetApproximatedDeviceMemory() {\n}\n")
        neutral = function(memory, "void ApproximatedDeviceMemory::ConfigureNeutralForAccount() {")
        self.assertIn("if (account_memory_gb_ > 0 || host_memory_gb_ > 0)", neutral)
        self.assertIn("approximated_device_memory_gb_ = 8;", neutral)


class StartupRecipeTests(unittest.TestCase):
    def apply(self, path, fixture):
        result = startup_configuration.apply(path, fixture)
        with self.assertRaises(ValueError):
            startup_configuration.apply(path, result)
        return result

    def test_sync_call_is_declared_without_reentrancy(self):
        result = self.apply(startup_configuration.MOJOM, MOJOM_FIXTURE)
        block = result[result.index("interface CmRendererStartup {"):]
        self.assertIn("[Sync, NoInterrupt]\n  GetAccountFingerprint() => "
                      "(array<uint8, 32> seed, uint32 algorithm);", block)
        self.assertLess(result.index("interface CmRendererStartup"),
                        result.index("// Configures the renderer.\ninterface RendererConfiguration"))
        with self.assertRaises(ValueError):
            startup_configuration.apply(startup_configuration.MOJOM, "interface Other {};\n")

    def test_browser_answers_on_the_io_thread_only_when_managed(self):
        result = self.apply(startup_configuration.BINDERS, BINDERS_FIXTURE)
        expose = result[result.index("void ChromeContentBrowserClient::ExposeInterfacesToRenderer("):]
        registration = expose[expose.index("if (cm_browser::IsManaged()) {"):]
        registration = registration[:registration.index("\n  }\n")]
        self.assertIn("registry->AddInterface<chrome::mojom::CmRendererStartup>(", registration)
        self.assertNotIn("task_runner", registration)
        self.assertIn("cm_browser::FingerprintSeed()", registration)
        self.assertIn("cm_browser::FingerprintAlgorithm()", registration)
        namespace = result[result.index("namespace {"):result.index("}  // namespace")]
        self.assertIn("class CmRendererStartupImpl", namespace)
        self.assertIn("mojo::MakeSelfOwnedReceiver(", namespace)
        self.assertIn('#include "mojo/public/cpp/bindings/self_owned_receiver.h"', result)
        self.assertEqual(startup_configuration.PRESERVE_FORMATTING, (startup_configuration.BINDERS,))

    def test_renderer_configures_before_anything_else_starts(self):
        result = self.apply(startup_configuration.CLIENT, CLIENT_FIXTURE)
        started = function(result, "void ChromeContentRendererClient::RenderThreadStarted() {")
        require = started.index("blink::WebAccountFingerprint::RequireConfiguration();")
        pull = started.index("ConfigureCmAccountFingerprintAtStartup(RenderThread::Get());")
        self.assertLess(require, pull)
        self.assertLess(pull, started.index("chrome_observer_"))
        helper = function(result, "void ConfigureCmAccountFingerprintAtStartup(")
        self.assertIn("startup->GetAccountFingerprint(&seed, &algorithm)", helper)
        self.assertNotIn("CHECK", helper)
        self.assertIn("if (blink::WebAccountFingerprint::Configure(value, algorithm)) {", helper)
        self.assertLess(result.index("void ConfigureCmAccountFingerprintAtStartup("),
                        result.index("void ChromeContentRendererClient::RenderThreadStarted()"))

    def test_initial_message_is_idempotent_and_invalidates_fonts_once(self):
        result = self.apply(startup_configuration.OBSERVER, OBSERVER_FIXTURE)
        self.assertIn("  if (blink::WebAccountFingerprint::Configure(seed, cm_browser_algorithm)) {\n"
                      "    blink::FontCache::Get().Invalidate();\n  }\n", result)
        self.assertEqual(result.count("Invalidate()"), 1)

    def test_unknown_sources_are_refused(self):
        with self.assertRaises(ValueError):
            startup_configuration.apply("chrome/unknown.cc", "")


class ElevationRecipeTests(unittest.TestCase):
    def test_switch_is_added_after_validation_in_the_browser_branch(self):
        result = windows_elevation.apply(windows_elevation.PATH, MODE_FIXTURE)
        self.assertLess(result.index('name != "user-data-dir"'),
                        result.index('command->AppendSwitch("do-not-de-elevate");'))
        self.assertLess(result.index('command->AppendSwitch("no-first-run");'),
                        result.index('command->AppendSwitch("do-not-de-elevate");'))
        with self.assertRaises(ValueError):
            windows_elevation.apply(windows_elevation.PATH, result)
        with self.assertRaises(ValueError):
            windows_elevation.apply("chrome/other.cc", MODE_FIXTURE)


def pinned_source():
    value = os.environ.get("CM_PRODUCT_PATCH_SOURCE")
    return Path(value) if value else None


def show(path):
    return subprocess.run(["git", "show", "HEAD:" + path], cwd=pinned_source(),
                          check=True, capture_output=True).stdout.decode()


def base_group(name, paths):
    directory = HERE / name
    sys.path.insert(0, str(directory))
    sys.modules.pop("patch_edits", None)
    spec = importlib.util.spec_from_file_location("cm_startup_" + name,
                                                  directory / "generate_patch.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    sys.path.pop(0)
    if name == "bootstrap":
        files = module.edit_sources({path: show(path) for path in module.INPUTS})
        files.update({path: module.addition(item) for item, path in module.ADDITIONS.items()})
    else:
        files = {path: module.transform(path, show(path)) for path in module.TARGETS}
        files.update({path: (directory / item).read_text() for item, path in module.ADDITIONS.items()})
    return {path: text for path, text in files.items() if path in paths}


@unittest.skipUnless(pinned_source(), "Set CM_PRODUCT_PATCH_SOURCE to a pristine pinned checkout")
class PinnedStartupTests(unittest.TestCase):
    """Unformatted recipe output for the touched files, on both platforms."""

    PATHS = (*startup_configuration.PATHS, ACCOUNT, "chrome/common/cm_browser_mode.cc",
             "third_party/blink/renderer/core/css/css_font_selector.cc",
             "third_party/blink/renderer/core/css/offscreen_font_selector.cc",
             "third_party/blink/renderer/core/frame/screen.cc")

    @classmethod
    def setUpClass(cls):
        base = {**base_group("fingerprint", cls.PATHS), **base_group("bootstrap", cls.PATHS)}
        cls.rendered = {}
        for platform in (MAC, WIN):
            additions = product_layers.additions(platform)
            files = {}
            for path in cls.PATHS:
                text = additions.get(path, base.get(path))
                files[path] = show(path) if text is None else text
            for recipe in product_layers.recipes(platform):
                for path in recipe.PATHS:
                    if path in files:
                        files[path] = recipe.apply(path, files[path])
            cls.rendered[platform] = files

    def test_every_renderer_pulls_before_its_first_task_on_both_platforms(self):
        for platform in (MAC, WIN):
            with self.subTest(platform=platform):
                client = self.rendered[platform][startup_configuration.CLIENT]
                started = function(client, "void ChromeContentRendererClient::RenderThreadStarted() {")
                lines = [line.strip() for line in started.splitlines()[1:8]]
                pull = lines.index("ConfigureCmAccountFingerprintAtStartup(RenderThread::Get());")
                self.assertEqual(lines[pull - 2], "blink::WebAccountFingerprint::RequireConfiguration();")
                self.assertIn("RequireConfiguration();", lines[pull - 1])
                observer = self.rendered[platform][startup_configuration.OBSERVER]
                self.assertIn("if (blink::WebAccountFingerprint::Configure(seed, cm_browser_algorithm)) {",
                              observer)
                mojom = self.rendered[platform][startup_configuration.MOJOM]
                self.assertIn("SetCmLocalServicesPolicy", mojom)
                self.assertIn("[Sync, NoInterrupt]", mojom)

    def test_old_abort_paths_are_gone_from_every_rendered_reader(self):
        for platform in (MAC, WIN):
            for path, text in self.rendered[platform].items():
                with self.subTest(platform=platform, path=path):
                    self.assertNotIn("(void)CurrentAccountFingerprint();", text)
                    self.assertNotIn("CHECK(!state.is_required", text)
            account = self.rendered[platform][ACCOUNT]
            self.assertIn("ConfigureNeutralForAccount();", account)
            self.assertIn("ConfigureAccountMediaProfile(seed);", account)
            configure = function(account, "bool WebAccountFingerprint::Configure(")
            self.assertLess(configure.index("return false;"),
                            configure.index("ConfigureAccountMediaProfile(seed);"))

    def test_only_windows_keeps_an_elevated_browser_in_place(self):
        mode = "chrome/common/cm_browser_mode.cc"
        self.assertNotIn("do-not-de-elevate", self.rendered[MAC][mode])
        windows = self.rendered[WIN][mode]
        initialize = function(windows, "bool Initialize() {")
        self.assertLess(initialize.index('name != kControl && name != kNetwork'),
                        initialize.index('"do-not-de-elevate"'))
        self.assertEqual(windows.count('"do-not-de-elevate"'), 1)

    def test_de_elevation_runs_after_initialize_and_honors_the_switch(self):
        delegate = show("chrome/app/chrome_main_delegate.cc")
        switches = show("chrome/common/chrome_switches.h")
        self.assertIn('kDoNotDeElevateOnLaunch[] = "do-not-de-elevate";', switches)
        auto = function(delegate, "std::optional<int> MaybeAutoDeElevate(")
        self.assertIn("switches::kDoNotDeElevateOnLaunch,", auto)
        self.assertIn("if (command_line.HasSwitch(no_restart_switch)) {\n      return std::nullopt;",
                      auto)
        basic = function(delegate, "std::optional<int> ChromeMainDelegate::BasicStartupComplete() {")
        self.assertIn("MaybeAutoDeElevate(command_line)", basic)
        self.assertIsNotNone(re.search(
            r"const base::CommandLine& command_line =\s+\*base::CommandLine::ForCurrentProcess\(\);",
            basic))
        # The bootstrap inserts Initialize() at the very top of this function.
        self.assertTrue(basic.startswith(
            "std::optional<int> ChromeMainDelegate::BasicStartupComplete() {\n"))
        bootstrap = base_group("bootstrap", ("chrome/app/chrome_main_delegate.cc",))
        edited = function(bootstrap["chrome/app/chrome_main_delegate.cc"],
                          "std::optional<int> ChromeMainDelegate::BasicStartupComplete() {")
        self.assertLess(edited.index("cm_browser::Initialize()"),
                        edited.index("MaybeAutoDeElevate(command_line)"))

    def test_renderer_startup_hooks_exist_once_in_upstream(self):
        started = function(show(startup_configuration.CLIENT),
                           "void ChromeContentRendererClient::RenderThreadStarted() {")
        self.assertIn("RenderThread* thread = RenderThread::Get();", started)
        render_thread = show("content/renderer/render_thread_impl.cc")
        init = function(render_thread, "void RenderThreadImpl::Init() {")
        self.assertLess(init.index("InitializeWebKit(&binders);"),
                        init.index("GetContentClient()->renderer()->RenderThreadStarted();"))
        self.assertLess(init.index("GetContentClient()->renderer()->RenderThreadStarted();"),
                        init.index("ExposeInterfacesToBrowser(std::move(binders));"))
        binders = show("content/browser/renderer_host/render_process_host_impl_receiver_bindings.cc")
        io_bind = function(binders, "void RenderProcessHostImpl::IOThreadHostImpl::BindHostReceiver(")
        self.assertIn("binders_->TryBindInterface(interface_name, &pipe)", io_bind)


if __name__ == "__main__":
    unittest.main()
