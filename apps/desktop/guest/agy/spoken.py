"""Whether the person said something in the conversation that did not come through here, such as in a
terminal that is closed by now.

Sent after beside.py, ahead of keeper.py, as one program. agy keeps a record beside each conversation
(docs/agy.md). It writes every message of the person's there as the model gets it, whichever program
that was said to, even if it ends right after. What a command in the background prints, a subagent
says or a timer wakes it with is there as something else. Google documents the record nowhere: where
there is none, or one of another kind, nothing is found, and beside.py is left to tell.
"""

import contextlib
import os
import time

BRAIN = os.path.join(os.path.expanduser("~"), ".gemini", "antigravity-cli", "brain")
RECORD = os.path.join(".system_generated", "logs", "transcript.jsonl")
WORDS, WORDS_END = "<USER_REQUEST>\n", "\n</USER_REQUEST>"
# In its mode for plans it sets this before a message that is no command, without the blanks around.
PLAN = "/plan"
# Of a long message it keeps some 2,000 bytes of either end.
MAX_HEAD_CHARS = 450
TIME = "%Y-%m-%dT%H:%M:%SZ"
MAX_ANSWER = 64 * 1024
MAX_LAST_ROW = 4 * 1024 * 1024


class Spoken:
    """What was said in the conversation the program has, from where it read it."""

    def __init__(self):
        self.session = None
        # The messages the program did not answer yet, and the reading of the past.
        self.asked, self.loading = [], None
        self.begin(None, is_new=True)

    def begin(self, session, is_new):
        """The program is about to read the conversation, or has a new one."""
        self.session = session
        self.path = path_of(session, BRAIN, os.sep + RECORD)
        self.at = 0 if is_new or self.path is None else end_of(self.path)
        self.began = time.strftime(TIME, time.gmtime())
        # What the program was given and has not written there yet, each with the number of its turn,
        # and whether it wrote any.
        self.given, self.turns, self.has_written = [], 0, False
        # The model said all it had to, as far as the program's own rows go.
        self.is_at_rest = True
        # Somebody spoke elsewhere, and did as this program was at rest.
        self.has_others = self.has_others_at_rest = False

    def passed_on(self, message):
        """The program was given that."""
        method, params = message.get("method"), message.get("params") or {}
        session = params.get("sessionId")
        if method == "session/load":
            self.begin(session, is_new=False)
            self.loading = message.get("id")
        elif method == "session/prompt":
            if session != self.session:
                self.begin(session, is_new=True)
            self.turns += not self.asked
            self.asked.append(message.get("id"))
            self.given.append((self.turns, heads_of(words_of(params.get("prompt") or []))))

    def answered(self, line):
        """The program said that."""
        if b'"method"' in line:
            if b'"user_message_chunk"' in line and self.loading is None:
                # Not of the past: a hook of the person's put it in, unless it is one of these, which
                # agy says back after a stop that left something unread.
                update = ((parsed(line) or {}).get("params") or {}).get("update") or {}
                said = head_of(words_of([update.get("content") or {}]))
                if not any(said.startswith(heads) for _, heads in self.given):
                    self.given.append((self.turns, (said,)))
        elif self.loading is not None or (self.asked and len(line) <= MAX_ANSWER):
            answered = (parsed(line) or {}).get("id")
            self.asked = [one for one in self.asked if one != answered]
            self.loading = None if self.loading == answered else self.loading

    def is_known(self, begins):
        """Whether the program knows all that was said, as far as that matters to the next message.
        One that runs a turn is not ended for what was said meanwhile, before the next `begins`."""
        self.look()
        return not (self.has_others if begins else self.has_others_at_rest)

    def look(self):
        """Reads on from where it was."""
        with contextlib.suppress(OSError), open(self.path or "", "rb") as file:
            if os.fstat(file.fileno()).st_size < self.at:
                # Another record, of which nobody can tell.
                self.has_others = self.has_others_at_rest = True
                self.at = 0
            file.seek(self.at)
            for row in file:
                if not row.endswith(b"\n"):
                    break
                self.at += len(row)
                self.hear(parsed(row) or {})

    def hear(self, row):
        kind = row.get("type")
        if kind != "USER_INPUT":
            # Once somebody else spoke it may be about the answer they got.
            if not self.has_others:
                self.is_at_rest = kind == "PLANNER_RESPONSE" and not row.get("tool_calls")
            return
        if not self.has_written and str(row.get("created_at")) < self.began:
            # It was there to be read: what no program had given to the model goes there with the
            # first message after.
            return
        words = plain(str(row.get("content")).removeprefix(WORDS))
        ours = next((one for one in self.given if words.startswith(one[1])), None)
        if ours is not None:
            self.given.remove(ours)
            # Of the turns before, all is there that ever will be: not what was stopped at once.
            # Those of one turn may come in another order.
            self.given = [one for one in self.given if one[0] >= ours[0]]
            self.has_written, self.is_at_rest = True, False
        else:
            self.has_others = True
            self.has_others_at_rest |= self.is_at_rest


def end_of(path):
    """Behind the last whole row there is."""
    with contextlib.suppress(OSError), open(path, "rb") as file:
        size = file.seek(0, os.SEEK_END)
        file.seek(max(0, size - MAX_LAST_ROW))
        return size - len(file.read().rpartition(b"\n")[2])
    return 0


def words_of(prompt):
    """What the person said, as the record has it in one piece."""
    return "".join(str(block.get("text")) for block in prompt if block.get("type") == "text")


def heads_of(words):
    """By which the record shows a message of these: one of them, by the mode it was said in."""
    return head_of(words), head_of(f"{PLAN} {words.lstrip()}".rstrip())


def head_of(words):
    is_whole = len(words) <= MAX_HEAD_CHARS
    return plain(words + WORDS_END if is_whole else words[:MAX_HEAD_CHARS])


def plain(words):
    """Without what agy leaves out there, or writes in another way."""
    return "".join(filter(str.isprintable, words)).replace("\ufffd", "")
