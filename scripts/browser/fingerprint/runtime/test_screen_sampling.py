"""Exercise the sample's display checkpoint across asynchronous probe work."""

import json
from pathlib import Path
import shutil
import subprocess
import unittest


DRIVER = r"""
const vm = require('node:vm');
const input = JSON.parse(require('node:fs').readFileSync(0, 'utf8'));
const fixture = { height: 1294, events: [] };
const window = {}; window.top = window;
const context = {
  fixture, window, navigator: { userActivation: { isActive: true, hasBeenActive: true } },
  constructor: { name: input.worker ? 'DedicatedWorkerGlobalScope' : 'Window' },
  isSecureContext: true, origin: 'https://example.com', location: { origin: 'https://example.com' }
};
if (!input.worker) context.document = {};
const changesDisplay = "async () => {fixture.events.push('later-probe'); fixture.height = 1295; await Promise.resolve(); return {}; }";
let source = input.source.replace('__CM_DEFAULT_OPTIONS__', JSON.stringify({fonts:input.fonts,speech:false,media:false}));
source = source.replace('__CM_DEVICE_SOURCE__', `globalThis.cmAccountDeviceProbe = async () => {
  fixture.events.push('device'); return typeof document === 'object' ? {screen:{availHeight:fixture.height}} : {};
};`);
source = source.replace('__CM_SCREEN_SOURCE__', `globalThis.cmAccountScreenProbe = async () => {
  fixture.events.push('screen'); return {screen:{availHeight:fixture.height}};
};`);
for (const token of ['__CM_RENDERING_SOURCE__','__CM_CANVAS_SOURCE__','__CM_AUDIO_SOURCE__']) {
  source = source.replace(token, changesDisplay);
}
Promise.resolve(vm.runInNewContext('(' + source + ')()', context, {timeout:1000}))
  .then(result => process.stdout.write(JSON.stringify({result,fixture})))
  .catch(error => {console.error(error); process.exitCode=1;});
"""


@unittest.skipUnless(shutil.which("node"), "Node is required for the actual sample control flow")
class ScreenSamplingTests(unittest.TestCase):
    def observe(self, *, fonts=False, worker=False):
        value = {"source": Path(__file__).with_name("sample.js").read_text(),
                 "fonts": fonts, "worker": worker}
        run = subprocess.run([shutil.which("node"), "-e", DRIVER], input=json.dumps(value),
                             capture_output=True, text=True, timeout=5, check=True)
        return json.loads(run.stdout)

    def test_display_pair_precedes_work_that_can_change_the_native_work_area(self):
        for fonts in (False, True):
            with self.subTest(fonts=fonts):
                observed = self.observe(fonts=fonts)
                result, fixture = observed["result"], observed["fixture"]
                self.assertEqual(result["device"]["screen"]["availHeight"], 1294)
                self.assertEqual(result["screen"]["value"]["screen"]["availHeight"], 1294)
                self.assertEqual(fixture["height"], 1295)
                self.assertLess(fixture["events"].index("screen"), fixture["events"].index("later-probe"))

    def test_worker_never_executes_or_invents_a_display_snapshot(self):
        observed = self.observe(worker=True)
        self.assertEqual(observed["result"]["screen"],
                         {"executed": False, "reason": "not_exposed_in_worker"})
        self.assertNotIn("screen", observed["result"]["device"])
        self.assertNotIn("screen", observed["fixture"]["events"])


if __name__ == "__main__":
    unittest.main()
