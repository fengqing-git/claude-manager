"""Offline contracts for the private production CDP bridge; no browser is run."""

import math
import os
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
sys.path.insert(0, str(HERE))
from bootstrap import control_session, devtools, devtools_session, windows_control
import generate_patch
import product_layers
import recipe_patch
from patch_edits import INPUTS, edit_sources

SOURCE = Path(os.environ.get(
    "CM_PRODUCT_PATCH_SOURCE",
    HERE.parents[2] / "target/browser-src-158/pristine/chromium-158.0.8127.108"))


class DevToolsContractTests(unittest.TestCase):
    def test_registration_follows_every_platform_layer_on_both_platforms(self):
        for platform in product_layers.PLATFORMS:
            recipes = product_layers.recipes(platform)
            self.assertEqual(recipes.count(devtools), 1)
            self.assertEqual(recipes[recipes.index(devtools):-1], product_layers.CONTROL_RECIPES)
            self.assertTrue(set(devtools.ADDITIONS) <= set(product_layers.additions()))
        self.assertLess(product_layers.recipes(product_layers.WINDOWS).index(windows_control),
                        product_layers.recipes(product_layers.WINDOWS).index(devtools))

    def test_browser_client_creates_independent_agents_and_retires_generations(self):
        source = (HERE / "cm_browser_devtools.cc").read_text()
        header = (HERE / "cm_browser_devtools.h").read_text()
        self.assertIn("std::map<std::string, std::unique_ptr<Client>> clients_", header)
        self.assertIn("CreateForBrowser(\n        nullptr,", source)
        self.assertIn("host_->AttachClient(this)", source)
        self.assertIn("host_->DetachClient(this)", source)
        self.assertIn("clients_.contains(generation)", source)
        self.assertIn("generations_.contains(generation)", source)
        self.assertIn('Reply(generation, "generation_reused")', source)
        self.assertIn("clients_.size() >= kDevToolsConnections", source)
        self.assertIn("generations_.size() >= kDevToolsGenerations", source)
        self.assertNotIn("generations_.clear()", source)
        for method in ("MayReadLocalFiles", "MayWriteLocalFiles", "AllowUnsafeOperations"):
            self.assertIn(f"bool {method}() override {{ return false; }}", source)
        self.assertRegex(source, r"->GetOriginalProfile\(\)\s*->GetPath\(\)\s*== profile_")
        self.assertIn("return DevToolsMayAttachToURL(url, is_webui);", source)
        self.assertIn("DevToolsMayAttachToURL(frame->GetLastCommittedURL(),", source)
        self.assertIn("frame->GetWebUI() != nullptr", source)
        self.assertNotIn("StartRemoteDebugging", source)
        self.assertNotIn("CreateServerSocket(", source)
        self.assertNotIn("AppendSwitch", source)

    def test_wire_limits_cover_global_memory_and_duplicate_keys(self):
        header = (HERE / "cm_browser_devtools_wire.h").read_text()
        source = (HERE / "cm_browser_devtools_wire.cc").read_text()
        for declaration in (
                "kDevToolsChunkBytes = 32768", "kDevToolsInputBytes = 4 * 1024 * 1024",
                "kDevToolsInputBudget = 8 * 1024 * 1024",
                "kDevToolsOutputBytes = 16 * 1024 * 1024",
                "kDevToolsOutputBudget = 32 * 1024 * 1024",
                "kDevToolsConnections = 8", "kDevToolsGenerations = 4096",
                "kDevToolsOutputPackets = 16 * 1024"):
            self.assertIn(declaration, header)
        self.assertIn("!FlatMembers(frame, object->size())", source)
        self.assertIn("base::Base64Encode(result.data) != *data", source)
        self.assertIn("command.index != next_index_", source)
        self.assertIn("command.data.size() > remaining_budget", source)

    def test_output_queue_takes_a_full_replay_per_connection_within_the_byte_budget(self):
        header = (HERE / "cm_browser_devtools_wire.h").read_text()
        limits = {name: math.prod(int(factor) for factor in value.split("*"))
                  for name, value in re.findall(
                      r"inline constexpr size_t (\w+) = ([0-9 *]+);", header)}
        packets = limits["kDevToolsOutputPackets"]
        surcharge = re.search(r"const size_t cost = packet\.data\.size\(\) \+ (\d+);",
                              devtools_session.METHODS)
        # V8 keeps 1,000 console messages and Blink 1,000 log entries per page.
        self.assertGreaterEqual(packets, 2 * 1000 * limits["kDevToolsConnections"])
        self.assertLessEqual(packets * int(surcharge.group(1)),
                             limits["kDevToolsOutputBudget"] // 4)
        self.assertLessEqual(packets * 1024, limits["kDevToolsOutputBudget"])
        native = (HERE / "cm_browser_devtools_wire_test.cc").read_text()
        self.assertIn("EXPECT_GE(kDevToolsOutputPackets, 2u * 1000u * kDevToolsConnections);",
                      native)


@unittest.skipUnless((SOURCE / "chrome/browser/BUILD.gn").is_file(),
                     "A pristine pinned source is required")
class DevToolsPinnedTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.originals = {path: (SOURCE / path).read_text() for path in INPUTS}
        cls.bootstrap = edit_sources(cls.originals)

    def inputs(self, windows=False):
        common = control_session.apply(devtools.COMMON, self.bootstrap[devtools.COMMON])
        control = control_session.apply(devtools.CONTROL,
                                       (HERE / "cm_browser_control.cc").read_text())
        if windows:
            control = windows_control.apply(devtools.CONTROL, control)
        return {devtools.COMMON: common, devtools.CONTROL: control,
                devtools.BROWSER: self.bootstrap[devtools.BROWSER],
                devtools.CONFIG: (HERE / "cm_browser_config.cc").read_text(),
                devtools.AGENT: (SOURCE / devtools.AGENT).read_text(),
                devtools.WORKER: (SOURCE / devtools.WORKER).read_text()}

    def test_workers_require_the_originating_frame_even_before_the_url_is_known(self):
        source = devtools.apply(devtools.WORKER, self.inputs()[devtools.WORKER])
        attach = source[source.index("bool DedicatedWorkerDevToolsAgentHost::AttachSession("):]
        self.assertIn("worker ? worker->GetAncestorRenderFrameHost() : nullptr", attach)
        self.assertLess(attach.index("MayAttachToRenderFrameHost("),
                        attach.index("session->CreateAndAddHandler<"))
        self.assertIn("    return false;", attach[:attach.index("session->CreateAndAddHandler<")])

    def test_every_target_checks_the_clients_url_policy_before_attach(self):
        source = devtools.apply(devtools.AGENT, self.inputs()[devtools.AGENT])
        attach = source[source.index("bool DevToolsAgentHostImpl::AttachInternal("):]
        self.assertLess(attach.index("MayAttachToURL(GetURL(), false)"),
                        attach.index("session->SetAgentHost(this)"))
        self.assertLess(attach.index("MayAttachToURL(GetURL(), false)"),
                        attach.index("if (!AttachSession(session))"))

    def test_ready_advertises_capability_and_preserves_platform_fields(self):
        for windows in (False, True):
            source = devtools.apply(devtools.CONTROL, self.inputs(windows)[devtools.CONTROL])
            self.assertEqual(source.count('"spawn_broker":1,"devtools":1'), 1)
            self.assertEqual(source.count('"event":"ready","devtools":1'), int(windows))
            self.assertEqual(source.count('static constexpr char kReady[]'), 2 * int(windows))
            self.assertIn("auto frame = ReadControlFrame(control_, base::TimeDelta::Max())", source)
            self.assertIn("&Session::HandleFrame", source)
            self.assertIn("frame && devtools_->Handle(*frame)", source)
            self.assertIn("Handle(frame ? ParseControlCommand(*frame) : std::nullopt)", source)
            self.assertIn("devtools_->Reset();", source[source.index("  void BeginClose() {"):])
            self.assertIn("class Session : public base::RefCountedDeleteOnSequence<Session>", source)
            self.assertIn(": base::RefCountedDeleteOnSequence<Session>(\n"
                          "            base::SingleThreadTaskRunner::GetCurrentDefault())", source)
            self.assertIn("friend class base::DeleteHelper<Session>;", source)

    def test_writer_is_serial_bounded_cancellable_and_off_the_ui(self):
        source = devtools.apply(devtools.CONTROL, self.inputs()[devtools.CONTROL])
        queue = source[source.index("  bool QueueDevToolsPacket("):
                       source.index("  void WriteDevTools(")]
        self.assertNotIn("WriteControlFrame(", queue)
        self.assertIn("kDevToolsOutputBudget - devtools_bytes_", queue)
        self.assertIn("devtools_packets_ >= kDevToolsOutputPackets", queue)
        self.assertIn("writer_->PostTask(", queue)
        self.assertIn("CreateSequencedTaskRunner(", source)
        writer = source[source.index("  void WriteDevTools("):
                        source.index("  void WroteDevTools(")]
        self.assertIn("base::TimeTicks::Now() + base::Seconds(5)", writer)
        self.assertIn("packet.cancelled->data.IsSet()", writer)
        self.assertIn("offset += kDevToolsChunkBytes", writer)
        self.assertIn("deadline - base::TimeTicks::Now()", writer)
        self.assertNotIn("BeginClose", writer)
        # The counters are plain size_t, so only the UI thread may touch them.
        self.assertNotIn("devtools_packets_", writer)
        self.assertNotIn("devtools_bytes_", writer)
        wrote = source[source.index("  void WroteDevTools("):source.index("  void HandleFrame(")]
        self.assertIn("DCHECK_CURRENTLY_ON(content::BrowserThread::UI);\n"
                      "    devtools_bytes_ -= cost;\n    --devtools_packets_;", wrote)
        self.assertIn("  size_t devtools_bytes_ = 0;\n  size_t devtools_packets_ = 0;", source)

    def test_duplicate_or_missing_patch_anchor_is_rejected(self):
        for windows in (False, True):
            for path, before in self.inputs(windows).items():
                after = devtools.apply(path, before)
                with self.assertRaises(ValueError):
                    devtools.apply(path, after)
                with self.assertRaises(ValueError):
                    devtools.apply(path, before + before)
                with self.assertRaises(ValueError):
                    devtools.apply(path, "missing anchors\n")

    def test_patch_applies_to_pristine_sources_without_touching_them(self):
        for windows in (False, True):
            changes = {p: devtools.apply(p, s) for p, s in self.inputs(windows).items()}
            changes.update({p: f.read_text() for p, f in devtools.ADDITIONS.items()})
            before = {p: self.inputs(windows)[p]
                      for p in (devtools.COMMON, devtools.BROWSER, devtools.AGENT, devtools.WORKER)}
            first, records = recipe_patch.make_patch(before, changes)
            second, second_records = recipe_patch.make_patch(before, changes)
            self.assertEqual((first, records), (second, second_records))
            with tempfile.TemporaryDirectory(prefix="cm-devtools-patch-") as directory:
                for path, text in before.items():
                    target = Path(directory) / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_text(text)
                checked = subprocess.run(["git", "apply", "--check", "--whitespace=error", "-"],
                                         cwd=directory, input=first, text=True, capture_output=True)
                self.assertEqual(checked.returncode, 0, checked.stderr)
            self.assertIn("cm_browser_devtools_wire_test.cc", changes[devtools.COMMON])
            self.assertIn("cm_browser_devtools.cc", changes[devtools.BROWSER])

    def test_production_debug_switch_policy_is_unchanged(self):
        mode = generate_patch.addition("cm_browser_mode.cc")
        self.assertIn("CM_BROWSER_DIAGNOSTIC_BUILD", mode)
        self.assertIn('"remote-debugging-pipe"', mode)
        self.assertNotIn("devtools", mode)
        for path in devtools.ADDITIONS:
            self.assertTrue(path.startswith(("chrome/browser/", "chrome/common/")))
        self.assertNotIn("chrome/common/cm_browser_mode.cc", devtools.PATHS)
        self.assertNotIn("chrome/common/cm_browser_ipc.cc", devtools.PATHS)

    def test_only_trusted_configuration_gets_exact_blank_page_exception(self):
        source = devtools.apply(devtools.CONFIG, self.inputs()[devtools.CONFIG])
        self.assertIn('url && (*url == "about:blank" || HttpUrlSyntax(url))', source)
        self.assertIn('configuration.raw_url == "about:blank"', source)
        control = source[source.index("std::optional<ControlCommand> ParseControlCommand("):]
        self.assertIn("HttpUrl(object->FindString(\"url\"))", control)
        self.assertNotIn("about:blank", control)

    def test_delegation_and_shutdown_are_rejected_before_native_dispatch(self):
        source = (HERE / "cm_browser_devtools.cc").read_text()
        dispatch = source[source.index("  void Dispatch(std::string message)"):]
        self.assertLess(dispatch.index("DevToolsRequestError(message)"),
                        dispatch.index("host_->DispatchProtocolMessage(this"))
        wire = (HERE / "cm_browser_devtools_wire.cc").read_text()
        for method in ("Target.exposeDevToolsProtocol", "Target.sendMessageToTarget",
                       "Target.createBrowserContext", "Target.disposeBrowserContext",
                       "Browser.close", "Browser.crash", "Browser.crashGpuProcess"):
            self.assertIn('"' + method + '"', wire)
        self.assertIn("TopLevelMembers(message, request->size())", wire)
        self.assertIn('response.Set("sessionId", *session)', wire)


if __name__ == "__main__":
    unittest.main()
