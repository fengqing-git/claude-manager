"""Optional runtime proof of native project disable isolation; takes a Claude binary path."""

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile


binary = sys.argv[1] if len(sys.argv) == 2 else shutil.which("claude")
if not binary:
    raise SystemExit("Claude binary unavailable")
with tempfile.TemporaryDirectory(prefix="cm-native-mcp-isolation-") as scratch:
    root = Path(scratch).resolve()
    results = []
    for disabled in (False, True):
        home = root / ("disabled" if disabled else "baseline")
        config = home / "config"
        project = home / "project"
        config.mkdir(parents=True)
        project.mkdir()
        marker = home / "started"
        stub = home / "mcp.py"
        stub.write_text('''import json,sys,pathlib
pathlib.Path(sys.argv[1]).write_text("started")
for line in sys.stdin:
 try:
  value=json.loads(line)
  if "id" in value:
   result={"protocolVersion":"2024-11-05","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}} if value.get("method")=="initialize" else {"tools":[]}
   print(json.dumps({"jsonrpc":"2.0","id":value["id"],"result":result}),flush=True)
 except Exception: pass
''')
        original = json.dumps({"mcpServers": {"cm-isolation-test": {
            "command": sys.executable, "args": ["-I", str(stub), str(marker)]}}})
        project.joinpath(".mcp.json").write_text(original)
        local = {"hasTrustDialogAccepted": True}
        if disabled:
            local["disabledMcpServers"] = ["cm-isolation-test"]
        config.joinpath(".claude.json").write_text(json.dumps({"projects": {str(project): local}}))
        config.joinpath("settings.json").write_text(json.dumps({"enabledMcpjsonServers": ["cm-isolation-test"]}))
        env = {**os.environ, "HOME": str(home), "CLAUDE_CONFIG_DIR": str(config),
               "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "DISABLE_AUTOUPDATER": "1"}
        outcome = subprocess.run([binary, "mcp", "list"], cwd=project, env=env,
                                 capture_output=True, timeout=20)
        results.append({"disabled": disabled, "exit": outcome.returncode,
                        "processStarted": marker.exists(),
                        "nativeDisabledStatus": "Disabled for this project" in outcome.stdout.decode(errors="replace"),
                        "sharedConfigUnchanged": project.joinpath(".mcp.json").read_text() == original,
                        "projectSettingsCreated": project.joinpath(".claude/settings.local.json").exists()})
    passed = (all(item["exit"] == 0 and item["sharedConfigUnchanged"] and not item["projectSettingsCreated"] for item in results)
              and results[0]["processStarted"] and not results[1]["processStarted"] and results[1]["nativeDisabledStatus"])
    print(json.dumps({"passed": passed, "cases": results}, sort_keys=True))
    if not passed:
        raise SystemExit(1)
