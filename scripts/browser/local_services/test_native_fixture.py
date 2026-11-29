"""Parse the exact test-only browser programs without executing browser APIs."""

import json
import os
from pathlib import Path
import re
import subprocess
import unittest


ROOT = Path(__file__).resolve().parents[3]
FIXTURES = ROOT / "crates/cm-daemon/src/browser"


class NativeFixturePrograms(unittest.TestCase):
    def test_browser_worker_and_service_worker_programs_parse(self):
        node = os.environ.get("CM_LOCAL_SERVICE_FIXTURE_NODE")
        if not node:
            self.skipTest("CM_LOCAL_SERVICE_FIXTURE_NODE is required")
        nonce = "cm-local-test-492ab7"
        base = f"http://host.cm.localhost:31419/{nonce}/"
        cases = (FIXTURES / "devtools_acceptance_local_cases.rs").read_text()
        bodies = re.findall(r'r#"(.*?)"#', cases, re.S)
        self.assertEqual(len(bodies), 17)
        programs = [
            "(async()=>{" + body.replace("$BASE", json.dumps(base)).replace(
                "$NONCE", json.dumps(nonce)).replace(
                "$CROSS", json.dumps(base.replace(":31419/", ":31420/")))
            + ";return 'parser-only';})"
            for body in bodies
        ]
        server = (FIXTURES / "devtools_acceptance_local_server.rs").read_text()
        action_match = re.search(r'let action = format!\(\s*r#"(.*?)"#', server, re.S)
        self.assertIsNotNone(action_match)
        action = action_match[1].format(nonce=nonce)
        programs.append(f"onmessage=async()=>postMessage(await ({action})());")
        shared_match = re.search(r'"(onconnect=e=>.*?)"\s*\)', server, re.S)
        self.assertIsNotNone(shared_match)
        programs.append(shared_match[1].format(action=action))
        html_match = re.search(r'fn html\(.*?r#"(.*?)"#', server, re.S)
        self.assertIsNotNone(html_match)
        html = json.dumps(html_match[1].format(nonce=nonce))
        worker_match = re.search(r'r#"(let pending=\[\];.*?)"#', server, re.S)
        self.assertIsNotNone(worker_match)
        programs.append(worker_match[1].format(nonce=nonce, html=html))
        completed = subprocess.run(
            [node, "--input-type=module", "-e",
             "import vm from 'node:vm';let data='';"
             "for await(const chunk of process.stdin)data+=chunk;"
             "const programs=JSON.parse(data);"
             "for(const [index,source] of programs.entries())"
             "new vm.Script(source,{filename:'owned-fixture-'+index+'.js'});"
             "process.stdout.write(JSON.stringify({parsed:programs.length}));"],
            input=json.dumps(programs), text=True, capture_output=True, timeout=10,
            check=False,
        )
        self.assertEqual(completed.returncode, 0, completed.stderr)
        self.assertEqual(completed.stderr, "")
        self.assertEqual(json.loads(completed.stdout), {"parsed": len(programs)})


if __name__ == "__main__":
    unittest.main()
