"""Reads what Apple's notary service answers (scripts/release/macos.sh).

  notary.py result <answer.json>   `<id> <status>` of `notarytool submit` or `notarytool info`
                                   with --output-format json (`- unknown` when it is not that)
  notary.py issues <log.json>      the problems `notarytool log` lists, one a line
  notary.py record <submit.json> <file> <record.json>
                                   keeps the submission of <file> (`notarytool submit` without
                                   --wait) in <record.json> and prints its id
  notary.py recorded <record.json> `<id> <file>` of a kept submission
"""

import datetime
import hashlib
import json
import os
import re
import sys

MAX_ISSUES = 40


def _load(path):
    try:
        with open(path, encoding="utf-8") as stream:
            value = json.load(stream)
    except (OSError, ValueError):
        return {}
    return value if isinstance(value, dict) else {}


def _word(value, spaces=False):
    pattern = r"[A-Za-z0-9-]{1,64}" if not spaces else r"[A-Za-z][A-Za-z ]{0,30}[A-Za-z]"
    return value if isinstance(value, str) and re.fullmatch(pattern, value) else None


def result(path):
    """`<id> <status>`; the status may be two words (`In Progress`), so it comes last."""
    answer = _load(path)
    print(_word(answer.get("id")) or "-", _word(answer.get("status"), spaces=True) or "unknown")


def _clean(value, limit=300):
    text = "".join(character if character.isprintable() else " " for character in str(value))
    return text[:limit]


def issues(path):
    log = _load(path)
    listed = log.get("issues")
    if not isinstance(listed, list) or not listed:
        print(f"Apple's log lists no problems (status: {_clean(log.get('statusSummary') or log.get('status') or '?')})")
        return
    for issue in listed[:MAX_ISSUES]:
        if not isinstance(issue, dict):
            continue
        where = _clean(issue.get("path") or "?")
        architecture = issue.get("architecture")
        suffix = f" [{_clean(architecture, 16)}]" if architecture else ""
        print(f"  {_clean(issue.get('severity') or 'issue', 16)}: {where}{suffix}: {_clean(issue.get('message') or '')}")
    if len(listed) > MAX_ISSUES:
        print(f"  ... and {len(listed) - MAX_ISSUES} more")


def record(path, artifact, out):
    """What a submission sent without waiting is followed by: its id and exactly which file."""
    submission = _word(_load(path).get("id"))
    if submission is None:
        print("notary.py: notarytool gave no submission id", file=sys.stderr)
        sys.exit(1)
    digest = hashlib.sha256()
    with open(artifact, "rb") as stream:
        while chunk := stream.read(1024 * 1024):
            digest.update(chunk)
    kept = {"v": 1, "id": submission, "file": os.path.basename(artifact), "size": os.path.getsize(artifact),
            "sha256": digest.hexdigest(),
            "submittedAt": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")}
    with open(out, "w", encoding="utf-8") as stream:
        json.dump(kept, stream, indent=2)
        stream.write("\n")
    print(submission)


def recorded(path):
    kept = _load(path)
    submission, artifact = _word(kept.get("id")), kept.get("file")
    if kept.get("v") != 1 or submission is None or not isinstance(artifact, str):
        print(f"notary.py: {path} is not a kept submission", file=sys.stderr)
        sys.exit(1)
    print(submission, _clean(artifact))


COMMANDS = {"result": (result, 1), "issues": (issues, 1), "record": (record, 3), "recorded": (recorded, 1)}


def main(arguments):
    if not arguments or arguments[0] not in COMMANDS or len(arguments) - 1 != COMMANDS[arguments[0]][1]:
        print(__doc__, file=sys.stderr)
        return 2
    COMMANDS[arguments[0]][0](*arguments[1:])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
