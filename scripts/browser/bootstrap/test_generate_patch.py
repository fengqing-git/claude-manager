"""Offline patch-generation contracts; no Chromium runtime acceptance is executed."""

import hashlib
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import generate_patch
import control_close
import diagnostic_build
import regional
from patch_edits import INPUTS, edit_sources, replace_once

SOURCE = HERE.parents[2] / "target/browser-engine/macos-arm64/src"


class BootstrapPatchTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        if not (SOURCE / ".git").is_dir():
            raise unittest.SkipTest("A pinned source checkout is required for offline patch checks")
        cls.originals = {name: generate_patch.git(SOURCE, "show", "HEAD:" + name) for name in INPUTS}
        cls.fixture = tempfile.TemporaryDirectory(prefix="cm-bootstrap-patch-", dir=SOURCE.parent.parent)
        cls.addClassCleanup(cls.fixture.cleanup)
        cls.source = Path(cls.fixture.name)
        subprocess.run(["git", "init", "--quiet", str(cls.source)], check=True)
        (cls.source / ".git/objects/info/alternates").write_text(str(SOURCE / ".git/objects") + "\n")
        subprocess.run(["git", "-C", str(cls.source), "update-ref", "HEAD",
                        generate_patch.git(SOURCE, "rev-parse", "HEAD").strip()], check=True)
        subprocess.run(["git", "-C", str(cls.source), "config", "remote.origin.url",
                        "https://chromium.googlesource.com/chromium/src.git"], check=True)
        for name, content in cls.originals.items():
            target = cls.source / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(content)

    def test_generates_a_reproducible_read_only_patch_for_the_pinned_source(self):
        before = {name: hashlib.sha256((self.source / name).read_bytes()).hexdigest() for name in INPUTS}
        first, receipt = generate_patch.generate(self.source, "macos-arm64")
        second, second_receipt = generate_patch.generate(self.source, "macos-arm64")
        self.assertEqual(first, second)
        self.assertEqual(receipt, second_receipt)
        self.assertEqual(receipt["build_status"], "not_run")
        self.assertEqual(receipt["runtime_gate"], "not_run")
        checked = subprocess.run(["git", "apply", "--check", "--whitespace=error", "-"],
                                 cwd=self.source, input=first, text=True, capture_output=True)
        self.assertEqual(checked.returncode, 0, checked.stderr)
        after = {name: hashlib.sha256((self.source / name).read_bytes()).hexdigest() for name in INPUTS}
        self.assertEqual(before, after)
        self.assertTrue(all(record["path"].startswith(("base/", "chrome/", "content/", "ui/", "third_party/blink/", "components/", "services/device/"))
                            for record in receipt["files"]))

    def test_foreign_revision_is_rejected_before_reading_or_writing_sources(self):
        original_git = generate_patch.git
        calls = []
        def foreign(source, *arguments):
            calls.append(arguments)
            return "0" * 40 if arguments == ("rev-parse", "HEAD") else original_git(source, *arguments)
        with patch.object(generate_patch, "git", side_effect=foreign):
            with self.assertRaisesRegex(ValueError, "revision"):
                generate_patch.generate(self.source, "macos-arm64")
        self.assertEqual(calls, [("rev-parse", "HEAD")])

    def test_local_target_modifications_are_rejected_without_reset(self):
        original_read = Path.read_bytes
        target = self.source / INPUTS[0]
        before = target.read_bytes()
        def changed(path, *arguments, **options):
            content = original_read(path, *arguments, **options)
            return content + b"\nfixture change\n" if path == target else content
        with patch.object(Path, "read_bytes", changed):
            with self.assertRaisesRegex(ValueError, "local changes"):
                generate_patch.generate(self.source, "macos-arm64")
        self.assertEqual(target.read_bytes(), before)

    def test_anchors_must_be_unique_and_all_inputs_must_be_present(self):
        for original in ("absent", "marker marker"):
            with self.assertRaises(ValueError):
                replace_once(original, "marker", "new value")
        modified = dict(self.originals)
        modified[INPUTS[0]] = modified[INPUTS[0]].replace("BasicStartupComplete()", "ChangedStartupComplete()")
        with self.assertRaises(ValueError):
            edit_sources(modified)

    def test_private_debugging_pipe_requires_an_explicit_gate_build(self):
        changed = edit_sources(self.originals)
        common = changed["chrome/common/BUILD.gn"]
        self.assertIn("cm_browser_gate_build = false", common)
        self.assertIn("CM_BROWSER_GATE_BUILD=false", common)
        self.assertIn("CM_BROWSER_DIAGNOSTIC_BUILD=$cm_browser_gate_build", common)
        self.assertNotIn("CM_BROWSER_GATE_BUILD=$cm_browser_gate_build", common)
        self.assertEqual(diagnostic_build.common(common, replace_once), common)
        mode = generate_patch.addition("cm_browser_mode.cc")
        self.assertIn('#if BUILDFLAG(CM_BROWSER_DIAGNOSTIC_BUILD)', mode)
        self.assertNotIn('CM_BROWSER_GATE_BUILD', mode)
        self.assertIn('name == "remote-debugging-pipe" && value.empty()', mode)
        self.assertIn('#if BUILDFLAG(CM_BROWSER_DIAGNOSTIC_BUILD) && BUILDFLAG(IS_MAC)\n'
                      '  command->AppendSwitch("use-mock-keychain");\n#endif', mode)

    def test_explicit_close_waits_for_persistence_and_eof_stays_fail_closed(self):
        source = generate_patch.addition("cm_browser_control.cc")
        self.assertEqual(control_close.apply(source, replace_once), source)
        handler = source[source.index('  void Handle('):source.index('  void BeginClose(')]
        self.assertLess(handler.index('if (!command)'), handler.index('if (closing_)'))
        self.assertIn('if (command->close) {\n      BeginClose();', handler)
        self.assertNotIn('ExitIgnoreUnloadHandlers', handler[handler.index('if (command->close)'):])
        close = source[source.index('  void BeginClose('):source.index('  void FinishClose(')]
        self.assertIn('ForEachLoadedStoragePartition', close)
        self.assertIn('partition->Flush();', close)
        self.assertIn('FlushCookieStore(', close)
        self.assertIn('base::BindOnce(&Session::FinishClose, base::WrapRefCounted(this))', close)
        self.assertNotIn('PostDelayedTask', close)

    def test_control_session_outlives_the_native_shutdown_callbacks(self):
        source = generate_patch.addition("cm_browser_control.cc")
        self.assertEqual(control_close.apply(source, replace_once), source)
        start = source[source.index('void StartControlOnUIThread()'):]
        self.assertIn('#include "base/no_destructor.h"', source)
        self.assertIn('static base::NoDestructor<scoped_refptr<Session>> session;', start)
        self.assertIn('CHECK(!*session);', start)
        self.assertIn('*session = base::MakeRefCounted<Session>(', start)
        self.assertIn('(*session)->ReadNext();', start)
        self.assertNotIn('auto session =', start)
        self.assertNotIn('KeepAlive', source)

    def test_account_regional_settings_use_native_initialization(self):
        changed = edit_sources(self.originals)
        mode = generate_patch.addition("cm_browser_mode.cc")
        self.assertIn('AppendSwitchASCII("lang", GetState().configuration->language)', mode)
        self.assertIn('AppendSwitchASCII("accept-lang", GetState().configuration->language)', mode)
        client = changed["chrome/browser/chrome_content_browser_client.cc"]
        self.assertIn('return cm_browser::Language();', client)
        self.assertIn('AppendSwitchASCII("cm-browser-timezone", cm_browser::Timezone())', client)
        timezone = changed["third_party/blink/renderer/core/timezone/timezone_controller.cc"]
        self.assertIn('SetTimeZoneOverride(String::FromUtf8(account_timezone))', timezone)
        self.assertIn('base::NoDestructor<std::unique_ptr<TimeZoneOverride>>', timezone)
        self.assertLess(timezone.index('base::i18n::SetDefaultIcuLocale(base::i18n::DefaultIcuLocaleSetterKey(), *language)'),
                        timezone.index('SetTimeZoneOverride(String::FromUtf8(account_timezone))'))
        self.assertNotIn('setenv(', timezone)
        self.assertNotIn('tzset(', timezone)
        self.assertEqual(regional.common(changed["chrome/common/BUILD.gn"], replace_once),
                         changed["chrome/common/BUILD.gn"])

    def test_geolocation_uses_account_provider_with_website_permissions(self):
        changed = edit_sources(self.originals)
        client = changed["chrome/browser/chrome_content_browser_client.cc"]
        self.assertIn('CreateAccountGeolocationProvider(cm_browser::Geolocation())', client)
        self.assertIn('ChromeContentBrowserClient::GetGeolocationSystemPermissionManager() {\n'
                      '  if (cm_browser::IsManaged()) {\n    return nullptr;', client)
        permissions = changed["components/embedder_support/permission_context_utils.cc"]
        self.assertIn('delegates.use_system_geolocation_permission) {', permissions)
        self.assertIn('std::make_unique<permissions::GeolocationPermissionContext>(', permissions)
        provider = generate_patch.addition("cm_browser_geolocation.cc")
        self.assertIn('return std::make_unique<AccountGeolocationProvider>', provider)
        self.assertIn('!permission_granted_', provider)
        self.assertIn('kPositionUnavailable', provider)
        self.assertNotIn('CoreLocation', provider)

    def test_device_permission_notification_follows_website_grant(self):
        changed = edit_sources(self.originals)
        source = changed["content/browser/geolocation/geolocation_service_impl.cc"]
        callback = source[source.index('void GeolocationServiceImpl::CreateGeolocationWithPermissionResult('):]
        denied = callback.index('permission_level == GeolocationPermissionLevel::kDenied')
        marker = callback.index('HasSwitch("cm-browser-account-geolocation")')
        notify = callback.index('UserDidOptIntoLocationServices()')
        binding = callback.index('geolocation_context->BindGeolocation(')
        self.assertLess(denied, marker)
        self.assertLess(marker, notify)
        self.assertLess(notify, binding)
        self.assertIn('PermissionStatus::DENIED', callback[denied:marker])
        mode = generate_patch.addition("cm_browser_mode.cc")
        self.assertLess(mode.index('GetState().configuration = std::move(configuration)'),
                        mode.index('AppendSwitch("cm-browser-account-geolocation")'))

    def test_full_url_validation_waits_until_post_early_initialization(self):
        changed = edit_sources(self.originals)
        delegate = changed["chrome/app/chrome_main_delegate.cc"]
        callback = delegate.index("ChromeMainDelegate::PostEarlyInitialization(")
        completion = delegate.index("cm_browser::CompleteInitialization()", callback)
        self.assertLess(completion, delegate.index("CommonEarlyInitialization();", callback))
        self.assertIn("return CHROME_RESULT_CODE_UNSUPPORTED_PARAM;", delegate[callback:completion + 120])

    def test_source_fingerprint_receipts_do_not_contain_private_seed_values(self):
        _, receipt = generate_patch.generate(self.source, "macos-arm64")
        self.assertNotIn("seed", receipt)
        self.assertEqual(receipt["revision"], "5ff9b21a37fbc784561076fb23670ae4694bb605")
        self.assertGreater(len(receipt["limitations"]), 0)


if __name__ == "__main__":
    unittest.main()
