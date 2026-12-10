import contextlib
import io
import json
import tempfile
import unittest
from pathlib import Path

import notary


class NotaryTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)

    def run_command(self, command, value):
        path = Path(self.directory.name) / "answer.json"
        path.write_text(value if isinstance(value, str) else json.dumps(value))
        output = io.StringIO()
        with contextlib.redirect_stdout(output):
            notary.COMMANDS[command](str(path))
        return output.getvalue()

    def test_result_reads_the_submission_and_its_status(self):
        answer = {"id": "2efe2717-52ef-43a5-96dc-0797e4ca1041", "status": "Accepted", "message": "Processing complete"}
        self.assertEqual(self.run_command("result", answer), "2efe2717-52ef-43a5-96dc-0797e4ca1041 Accepted\n")
        self.assertEqual(self.run_command("result", {"id": "x", "status": "Invalid"}), "x Invalid\n")

    def test_a_wait_that_ran_out_has_no_status_and_info_says_in_progress(self):
        timeout = {"id": "b87cfa91-9e67-425e-8a0e-5e129b366154",
                   "message": "Timeout of 1800 second(s) was reached before processing completed."}
        self.assertEqual(self.run_command("result", timeout), "b87cfa91-9e67-425e-8a0e-5e129b366154 unknown\n")
        info = {"id": "b87cfa91-9e67-425e-8a0e-5e129b366154", "status": "In Progress", "name": "upload.zip"}
        self.assertEqual(self.run_command("result", info), "b87cfa91-9e67-425e-8a0e-5e129b366154 In Progress\n")

    def test_result_of_anything_else_is_unknown(self):
        for value in ["", "not json", "[]", {"status": "Accepted; rm -rf /"}]:
            self.assertEqual(self.run_command("result", value), "- unknown\n", value)
        self.assertEqual(self.run_command("result", {"id": "a b", "status": "Accepted"}), "- Accepted\n")

    def test_issues_name_each_program_and_message(self):
        log = {"status": "Invalid", "issues": [
            {"severity": "error", "path": "upload.zip/Claude Manager.app/Contents/Resources/mcp/chrome-devtools/node",
             "message": "The executable requests the com.apple.security.get-task-allow entitlement.",
             "architecture": "arm64"},
            {"severity": "error", "path": "upload.zip/Claude Manager.app/Contents/MacOS/xray",
             "message": "The signature does not include a secure timestamp.\x1b[31m"}]}
        output = self.run_command("issues", log)
        self.assertIn("error: upload.zip/Claude Manager.app/Contents/Resources/mcp/chrome-devtools/node [arm64]: "
                      "The executable requests the com.apple.security.get-task-allow entitlement.", output)
        self.assertIn("Contents/MacOS/xray: The signature does not include a secure timestamp. [31m", output)
        self.assertNotIn("\x1b", output)

    def test_a_log_without_issues_says_so(self):
        self.assertIn("no problems", self.run_command("issues", {"status": "Accepted", "issues": None}))
        self.assertIn("no problems", self.run_command("issues", "garbage"))

    def test_long_logs_are_cut(self):
        log = {"issues": [{"severity": "error", "path": f"p{index}", "message": "m"} for index in range(50)]}
        lines = self.run_command("issues", log).splitlines()
        self.assertEqual(len(lines), notary.MAX_ISSUES + 1)
        self.assertEqual(lines[-1], "  ... and 10 more")


if __name__ == "__main__":
    unittest.main()
