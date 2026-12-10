"""Reads what Apple's notary service answers (scripts/release/macos.sh).

  notary.py result <answer.json>   `<id> <status>` of `notarytool submit` or `notarytool info`
                                   with --output-format json (`- unknown` when it is not that)
  notary.py issues <log.json>      the problems `notarytool log` lists, one a line
"""

import json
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


COMMANDS = {"result": result, "issues": issues}


def main(arguments):
    if len(arguments) != 2 or arguments[0] not in COMMANDS:
        print(__doc__, file=sys.stderr)
        return 2
    COMMANDS[arguments[0]](arguments[1])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
