"""What the guest's history.py makes of session folders, for the Rust reader's cross-check.

Run: python3 -I history_cross_check.py <guest claude-gui folder> <session folder>...
Each session folder holds one <session>.jsonl. Prints one JSON array: per folder, the items
read_session answers within send_session's limits, the title, the list row and each image.
"""

import json
import os
import sys

guest = sys.argv[1]
reader = {"__name__": "cross_check"}
for part in ("history.py", "subagents.py"):
    with open(os.path.join(guest, part), encoding="utf-8") as source:
        exec(compile(source.read(), part, "exec"), reader)  # noqa: S102

answers = []
for folder in sys.argv[2:]:
    key = next(name[:-6] for name in sorted(os.listdir(folder)) if name.endswith(".jsonl"))
    items, is_partial = reader["read_session"](folder, key)
    kept, was_cut = reader["newest_within_limits"](items)
    items = [item for item, _ in kept]
    images = {}
    for item in items:
        if item["k"] == "user" and item.get("ref"):
            found = []
            for index in range(min(item["images"], 100)):
                try:
                    found.append(list(reader["read_image"](folder, key, item["ref"], index)))
                except (ValueError, IndexError, AttributeError, TypeError):
                    found.append(None)
            images[item["ref"]] = found
    sessions, _ = reader["list_sessions"](folder)
    answers.append(
        {
            "folder": folder,
            "items": items,
            "isPartial": is_partial or was_cut,
            "title": list(reader["session_title"](folder, key)),
            "sessions": sessions,
            "images": images,
        }
    )
json.dump(answers, sys.stdout, ensure_ascii=False)
