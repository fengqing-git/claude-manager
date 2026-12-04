"""Offline tests for native patch pinning and source safety."""

from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from generate_patch import create_patch, inspect_source, source_lists
from patch_edits import INPUTS, PINS, replace_once


def fixture_sources() -> dict[str, str]:
    header, implementation, browser, mojom, service_h, service, context, build = INPUTS
    return {
        header: '#include "services/network/public/mojom/network_context.mojom-forward.h"\n'
                '  virtual bool ShouldRunOutOfProcessSystemDnsResolution();\n',
        implementation: 'bool ContentBrowserClient::ShouldRunOutOfProcessSystemDnsResolution() {\n',
        browser: '  return network_service_params;\n',
        mojom: 'struct NetworkServiceParams {\n',
        service_h: '#include "services/network/devtools_durable_msg_collector.h"\n'
                   '  bool quic_disabled() const { return quic_disabled_; }\n'
                   '  bool quic_disabled_ = false;\n',
        service: '#include "services/network/network_service.h"\n'
                 '  initialized_ = true;\n'
                 '  host_resolver_options.insecure_dns_mode = params->initial_insecure_dns_mode;\n'
                 '  host_resolver_factory_ = std::make_unique<net::HostResolver::Factory>();\n'
                 'void NetworkService::SetParams(mojom::NetworkServiceParamsPtr params) {\n'
                 '    const std::vector<net::IPEndPoint>& fallback_doh_nameservers) {\n'
                 '  overrides.dns_over_https_config = dns_over_https_config;\n'
                 '  overrides.allow_dns_over_https_upgrade =\n'
                 '      base::FeatureList::IsEnabled(features::kDnsOverHttpsUpgrade);\n'
                 '  overrides.fallback_doh_nameservers = fallback_doh_nameservers;\n',
        context: '#include "services/network/network_context.h"\n'
                 '  if (params_->socket_brokers) {\n'
                 '    builder.set_client_socket_factory(\n'
                 '  auto result =\n'
                 '      URLRequestContextOwner(std::move(pref_service), builder.Build());\n',
        build: 'import("//testing/libfuzzer/fuzzer_test.gni")\n'
               'component("network_service") {\n  sources = [\n'
               'source_set("tests") {\n  testonly = true\n\n  sources = [\n',
    }


class GeneratePatchTest(unittest.TestCase):
    def test_accepts_the_pin_and_does_not_change_the_inputs(self):
        original = fixture_sources()
        baseline = dict(original)
        for revision in PINS:
            result = create_patch(original, revision)
            self.assertIn('cm_browser_managed', result)
            self.assertIn('ConfigureCmBrowserNetworkParams', result)
            self.assertIn('+++ b/services/network/cm_broker_client.cc', result)
            self.assertNotIn('--no-sandbox', result)
        self.assertEqual(original, baseline)

    def test_unknown_revision_fails_before_generating_output(self):
        with self.assertRaises(ValueError):
            create_patch(fixture_sources(), "0" * 40)

    def test_missing_source_is_rejected(self):
        original = fixture_sources()
        original.pop(INPUTS[0])
        with self.assertRaises(ValueError):
            create_patch(original, next(iter(PINS)))

    def test_missing_or_repeated_anchor_is_rejected(self):
        for source in ["", "anchor anchor"]:
            with self.assertRaises(ValueError):
                replace_once(source, "anchor", "new value")

    def test_dirty_source_is_rejected_without_writing_it(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            with patch("generate_patch.subprocess.check_output", side_effect=[
                next(iter(PINS)) + "\n", " M services/network/network_context.cc\n"
            ]):
                with self.assertRaisesRegex(ValueError, "modified"):
                    inspect_source(root)
            self.assertEqual(list(root.iterdir()), [])

    def test_symlink_input_is_rejected(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / INPUTS[0]
            path.parent.mkdir(parents=True)
            target = root / "target-header"
            target.write_text("protected source\n")
            path.symlink_to(target)
            with patch("generate_patch.subprocess.check_output", side_effect=[
                next(iter(PINS)) + "\n", ""
            ]):
                with self.assertRaisesRegex(ValueError, "Unsafe"):
                    inspect_source(root)
            self.assertEqual(target.read_text(), "protected source\n")

    def test_native_modules_are_small_ordinary_files(self):
        root = Path(__file__).resolve().parent
        sources, tests = source_lists()
        for name in sources + tests:
            path = root / name
            self.assertFalse(path.is_symlink())
            self.assertLess(len(path.read_text().splitlines()), 400, name)


if __name__ == "__main__":
    unittest.main()
