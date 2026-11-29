"""Controller for a fresh fixture VM, driven only over its own CM shell stream."""

import base64
import hashlib
import json
import os
from pathlib import Path
import platform
import pwd
import re
import stat
import subprocess
import sys
import time

MODULES = {"image_api.py", "image_png.py", "image_probe.py"}


def line(limit):
    data = sys.stdin.buffer.readline(limit + 1)
    if len(data) > limit or not data.endswith(b"\n"):
        raise ValueError("invalid fixture command")
    value = json.loads(data)
    if type(value) is not dict:
        raise ValueError("invalid fixture command")
    return value


def reply(value):
    print(json.dumps(value, separators=(",", ":")), flush=True)


def upload_roots(base=Path("/tmp")):
    result = []
    for path in base.glob("cm-paste-*"):
        if len(result) >= 16 or re.fullmatch(r"cm-paste-[0-9a-f]{32}", path.name) is None:
            raise ValueError("fixture VM is not empty")
        metadata = path.lstat()
        if not stat.S_ISDIR(metadata.st_mode) or metadata.st_uid != os.getuid() or stat.S_IMODE(metadata.st_mode) != 0o700:
            raise ValueError("invalid fixture upload directory")
        files = []
        for source in path.iterdir():
            metadata = source.lstat()
            if (len(files) >= 16 or re.fullmatch(r"[0-9a-f]{32}\.png", source.name) is None
                    or not stat.S_ISREG(metadata.st_mode) or metadata.st_nlink != 1
                    or metadata.st_uid != os.getuid() or stat.S_IMODE(metadata.st_mode) != 0o600
                    or metadata.st_size > 8 * 1024 * 1024):
                raise ValueError("invalid fixture upload file")
            files.append({"bytes": metadata.st_size, "mode": "0600"})
        result.append({"name": path.name, "mode": "0700", "files": files})
    return result


def restore(original, backup, launcher):
    if original.is_symlink() and os.readlink(original) == str(launcher):
        backup.replace(original)
        return True
    return False


def run():
    os.umask(0o077)
    if sys.platform != "linux":
        raise ValueError("the controller requires the fresh Linux fixture VM")
    request = line(128 * 1024)
    if set(request) != {"nonce", "binary", "sha256", "modules", "cwd"}:
        raise ValueError("invalid fixture bootstrap")
    nonce = request["nonce"]
    if type(nonce) is not str or re.fullmatch(r"[0-9a-f]{32}", nonce) is None or set(request["modules"]) != MODULES:
        raise ValueError("invalid fixture bootstrap")
    binary = Path(request["binary"])
    if (not binary.is_absolute() or binary.is_symlink() or not binary.is_file()
            or binary.stat().st_size != 328459544):
        raise ValueError("invalid public CLI path")
    sha = hashlib.sha256(binary.read_bytes()).hexdigest()
    if sha != request["sha256"]:
        raise ValueError("public CLI does not match its official checksum")
    if upload_roots():
        raise ValueError("the fixture VM already has image sessions")
    root = Path("/tmp/cm-image-transport-" + nonce)
    root.mkdir(mode=0o700)
    for name in MODULES:
        data = base64.b64decode(request["modules"][name], validate=True)
        if len(data) > 32 * 1024:
            raise ValueError("fixture module is too large")
        (root / name).write_bytes(data)
    for name in ["config", "cwd", "tmp"]:
        (root / name).mkdir(mode=0o700)
    sys.path.insert(0, str(root))
    from image_api import DUMMY_KEY, FixtureApi
    from image_png import create, fingerprint
    from image_probe import environment, flags, history, save
    cwd = Path(request["cwd"])
    if not cwd.is_absolute() or cwd.resolve(strict=True) != cwd or not cwd.is_dir():
        raise ValueError("invalid private shared project")
    api = FixtureApi()
    env = environment(root, api)
    original = Path(pwd.getpwuid(os.getuid()).pw_dir) / ".local/bin/claude"
    backup = original.with_name(".claude-image-fixture-" + nonce)
    launcher = root / "launch-claude"
    installed = False
    restored = False
    try:
        if (not original.is_symlink() or original.resolve(strict=True) != binary
                or backup.is_symlink() or backup.exists()):
            raise ValueError("only the fresh fixture VM's public CLI symlink may be temporarily replaced")
        version = subprocess.run([str(binary), "--bare", "--version"], cwd=cwd, env=env,
                                 stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                 timeout=15, check=True).stdout.decode().strip()
        if "2.1.316" not in version:
            raise ValueError("the fixture requires public CLI 2.1.316")
        save(root / "settings.json", {"disableAllHooks": True, "hooks": {}, "enabledPlugins": {},
                                     "permissions": {"allow": ["Read(/tmp/cm-paste-*/**)"]}})
        save(root / "config/.claude.json", {"hasCompletedOnboarding": True, "lastOnboardingVersion": "2.1.316",
             "theme": "dark", "customApiKeyResponses": {"approved": [DUMMY_KEY[-20:]], "rejected": []},
             "projects": {str(cwd): {"hasTrustDialogAccepted": True, "projectOnboardingSeenCount": 1}}})
        launcher.write_text("#!" + sys.executable + "\nimport os\nos.execve("
                            + repr(str(binary)) + ", [" + repr(str(binary)) + "] + __import__('sys').argv[1:], "
                            + repr(env) + ")\n")
        launcher.chmod(0o700)
        original.rename(backup)
        try:
            original.symlink_to(launcher)
        except BaseException:
            backup.rename(original)
            raise
        installed = True
        session = nonce[:8] + "-" + nonce[8:12] + "-" + nonce[12:16] + "-" + nonce[16:20] + "-" + nonce[20:]
        pngs = [create(nonce + "-one"), create(nonce + "-two")]
        expected = [fingerprint(png) for png in pngs]
        reply({"stage": "ready", "nonce": nonce, "cwd": str(cwd), "session": session,
               "args": flags(binary, root)[1:] + ["--session-id", session],
               "images": [base64.b64encode(png).decode() for png in pngs], "expectedImages": expected,
               "cliVersion": version, "cliSha256": sha, "guestPlatform": sys.platform,
               "guestMachine": platform.machine(), "guestBootId": Path("/proc/sys/kernel/random/boot_id").read_text().strip()})
        for _ in range(16):
            command = line(1024)
            if set(command) != {"op"}:
                raise ValueError("invalid fixture operation")
            if command["op"] == "snapshot":
                reply({"stage": "snapshot", "apiReceipts": api.receipts, "apiRequests": api.requests,
                       "blockedExternalRequests": api.blocked_external, "blockedHosts": api.blocked_hosts,
                       "uploadRoots": upload_roots()})
            elif command["op"] == "verify":
                deadline = time.monotonic() + 5
                while upload_roots() and time.monotonic() < deadline:
                    time.sleep(0.05)
                roots = upload_roots()
                if roots:
                    raise ValueError("closed CM session left its image upload directory")
                embedded, transcripts = history(root, session)
                matches = lambda found: all(any(item["rgbaSha256"] == image["rgbaSha256"] for item in found) for image in expected)
                if (not matches(embedded) or len(api.receipts) != 1
                        or not matches(api.receipts[0]["images"])):
                    raise ValueError("the real CM transfer did not embed both synthetic images")
                previous = len(api.receipts)
                resumed = subprocess.run(flags(binary, root) + ["--resume", session, "--print", "CM_TRANSPORT_RESUME_ONLY", "--output-format", "json"],
                                         cwd=cwd, env=env, stdin=subprocess.DEVNULL,
                                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=60, check=False)
                (root / "resume.stdout").write_bytes(resumed.stdout)
                (root / "resume.stderr").write_bytes(resumed.stderr)
                if resumed.returncode != 0 or not matches([item for receipt in api.receipts[previous:] for item in receipt["images"]]):
                    raise ValueError("resume did not preserve the real CM images after session cleanup")
                reply({"stage": "verified", "historyEmbedded": True, "transcripts": transcripts,
                       "ownUploadRootsRemoved": True, "resumePixelsMatch": True, "apiReceipts": api.receipts,
                       "blockedExternalRequests": api.blocked_external, "cliStillSame": hashlib.sha256(binary.read_bytes()).hexdigest() == sha})
            elif command["op"] == "finish":
                break
            else:
                raise ValueError("unknown fixture operation")
    finally:
        if installed:
            restored = restore(original, backup, launcher)
        api.close()
        reply({"stage": "finished", "ownLauncherRestored": restored})


if __name__ == "__main__":
    try:
        run()
    except BaseException:
        print("isolated image transport controller failed", file=sys.stderr, flush=True)
        raise SystemExit(1)
