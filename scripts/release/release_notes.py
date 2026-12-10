"""Release notes that need more than the --notes file (scripts/release/macos.sh).

  release_notes.py with-notice <notes.json or -> <notice.json> <version> <out.json>
      the notes with the notice appended to each of their languages ({version} filled in), or
      the notice alone when there are no notes; a notice already there is not added twice
"""

import json
import sys


def with_notice(notes_path, notice_path, version, out):
    notes = {}
    if notes_path != "-":
        with open(notes_path, encoding="utf-8") as stream:
            notes = json.load(stream)
    with open(notice_path, encoding="utf-8") as stream:
        notice = json.load(stream)
    merged = {}
    for language in notes or notice:
        text = notes.get(language, "").rstrip()
        added = notice.get(language, "").replace("{version}", version)
        if not added or added in text:
            merged[language] = text
        else:
            merged[language] = f"{text}\n\n{added}" if text else added
    with open(out, "w", encoding="utf-8") as stream:
        stream.write(json.dumps(merged, ensure_ascii=False, indent=2) + "\n")


def main(arguments):
    if len(arguments) != 5 or arguments[0] != "with-notice":
        print(__doc__, file=sys.stderr)
        return 2
    with_notice(*arguments[1:])
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
