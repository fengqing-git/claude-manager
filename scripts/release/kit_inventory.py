"""The release kit's inventory, kit.json (scripts/release/kit.sh, docs/release.md 〈兩人發版〉).

  kit_inventory.py write <folder> <team> <sha1> <name> <notAfter>
      writes <folder>/kit.json: what the kit holds and each file's SHA-256; no secret goes in it
  kit_inventory.py check <folder> <team>
      checks a mounted kit against its kit.json: exactly the files it lists, each with its
      SHA-256, no links; prints "<SHA-1> <keyId or -> <issuerId or ->"
"""

import hashlib
import json
import os
import re
import stat
import sys
import time


def fail(message):
    print(f"kit.sh: {message}", file=sys.stderr)
    sys.exit(1)


def write(folder, team, sha1, name, not_after):
    files = []
    for top, dirs, names in os.walk(folder):
        dirs.sort()
        for entry in sorted(names):
            path = os.path.join(top, entry)
            relative = os.path.relpath(path, folder)
            with open(path, "rb") as stream:
                data = stream.read()
            files.append({"path": relative, "size": len(data), "sha256": hashlib.sha256(data).hexdigest()})
    notary = None
    notary_file = os.path.join(folder, "release", "notary", "notary.json")
    if os.path.isfile(notary_file):
        with open(notary_file, encoding="utf-8") as stream:
            value = json.load(stream)
        notary = {"keyId": value["keyId"], "issuerId": value["issuerId"]}
    kit = {"v": 1, "team": team, "identity": {"sha1": sha1, "name": name, "notAfter": not_after},
           "createdAt": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "notary": notary, "files": files}
    with open(os.path.join(folder, "kit.json"), "x", encoding="utf-8") as stream:
        json.dump(kit, stream, indent=2, ensure_ascii=False)
        stream.write("\n")


def check(folder, team):
    try:
        with open(os.path.join(folder, "kit.json"), encoding="utf-8") as stream:
            kit = json.load(stream)
    except (OSError, ValueError):
        fail("this image holds no release kit")
    if kit.get("v") != 1 or kit.get("team") != team:
        fail(f"this kit is not a version 1 kit for team {team}")
    sha1 = kit.get("identity", {}).get("sha1", "")
    if not re.fullmatch(r"[0-9a-f]{40}", sha1):
        fail("the kit names no identity")
    listed = {}
    for item in kit.get("files", []):
        path = item.get("path", "")
        parts = path.split("/")
        if not path or path.startswith("/") or ".." in parts or "" in parts or path == "kit.json":
            fail(f"the kit lists a bad path: {path!r}")
        listed[path] = item
    present = set()
    for top, dirs, names in os.walk(folder):
        for entry in dirs + names:
            path = os.path.join(top, entry)
            relative = os.path.relpath(path, folder)
            if relative.startswith(".fseventsd") or relative in (".Trashes", ".DS_Store"):
                continue
            info = os.lstat(path)
            if stat.S_ISLNK(info.st_mode):
                fail(f"the kit holds a link: {relative}")
            if stat.S_ISREG(info.st_mode) and relative != "kit.json":
                present.add(relative)
    if present != set(listed):
        fail("the kit's files are not the ones kit.json lists")
    for path, item in listed.items():
        with open(os.path.join(folder, path), "rb") as stream:
            data = stream.read()
        if len(data) != item.get("size") or hashlib.sha256(data).hexdigest() != item.get("sha256"):
            fail(f"{path} in the kit is damaged")
    for needed in ("identity.p12", "identity.cer", "release/updates/release-private.pem"):
        if needed not in listed:
            fail(f"the kit has no {needed}")
    notary = kit.get("notary") or {}
    print(sha1, notary.get("keyId") or "-", notary.get("issuerId") or "-")


if __name__ == "__main__":
    commands = {"write": (write, 5), "check": (check, 2)}
    if len(sys.argv) < 2 or sys.argv[1] not in commands or len(sys.argv) - 2 != commands[sys.argv[1]][1]:
        print(__doc__, file=sys.stderr)
        sys.exit(2)
    commands[sys.argv[1]][0](*sys.argv[2:])
