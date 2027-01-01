"""How the daemon and the keeper write to each other, one line at a time.

Sent after ../codex/outbox.py, ahead of masks.py, as one program. A line that begins with `{` is
the app's own. Any other is one of `agy acp`'s, on its way from it or to it: its number, a space and
the line as it was said. Each side counts from 1, so that whoever comes back after a break can name
the last one it has. A line longer than the app's log keeps goes in pieces, `<number>+ <piece>` for
all but the last: shortened, a message of the person's would not be known again.
"""

import json

# With its number a piece stays below what the app's log keeps of a line, MAX_LINE.
PIECE = 960 * 1024


def numbered(number, line):
    """`line` as it goes over the wire, in as many pieces as it takes."""
    if len(line) <= PIECE:
        return b"%d %b\n" % (number, line)
    starts = range(0, len(line), PIECE)
    return b"".join(
        b"%d%b %b\n" % (number, b"+" if start + PIECE < len(line) else b"", line[start : start + PIECE])
        for start in starts
    )


def parsed(data):
    """A message; None for anything else, which must not end the program that reads it."""
    try:
        message = json.loads(data)
    except (ValueError, RecursionError):
        return None
    return message if isinstance(message, dict) else None


class Joiner:
    """Puts the numbered lines together again."""

    def __init__(self):
        self.number, self.pieces = None, []

    def take(self, line):
        """(the number, the whole line) once its last piece came, else None. ValueError for what is
        no numbered line."""
        head, _, piece = line.partition(b" ")
        has_more = head.endswith(b"+")
        number = int(head[:-1] if has_more else head)
        if number != self.number:
            self.number, self.pieces = number, []
        self.pieces.append(piece)
        if has_more:
            return None
        whole = b"".join(self.pieces)
        self.number, self.pieces = None, []
        return number, whole
