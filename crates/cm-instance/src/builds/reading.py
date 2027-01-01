"""Reads a command line as the commands and words it is made of, for `looking.py`, which says whether
all of them only look.

Sent ahead of `looking.py` and `agy_guard.py`, as one program. Whatever is not understood for certain
raises `Changes`: a line is let through for what is known of it, never for what is not. What only
becomes known as the line runs (`$x`, `*`, `$(…)`) is said of each word, as it may turn into an option.
"""

import re

NOWHERE = ("/dev/null", "/dev/stdout", "/dev/stderr")
MAX_DEPTH = 6
#: The programs a word is given to that end with `;`, which is then written `\\;`.
FIND_RUNS = frozenset(("-exec", "-execdir", "-ok", "-okdir"))
REDIRECTION = re.compile(r"(\d*|&)(<<<|<<-?|<&|<>|<\(|<|>>|>&|>\||>\(|>)")
#: `${name}`, `${name:-other}`, `${name%.rs}`: none that runs what the variable holds.
IN_BRACES = re.compile(
    r"\{#?[A-Za-z_]\w*(\[(\d+|[@*])\])?(:?[-+?][^{}$`'\"\\]*|:\d+(:\d+)?|(##?|%%?|//?)[^{}$`'\"\\]*|\^\^?|,,?)?\}"
)
VARIABLE = re.compile(r"[A-Za-z_]\w*|[0-9@*#?$!-]")
SPREAD = re.compile(r"\{[\w./*-]*(,[\w./*-]*)+\}|\{\w+\.\.\w+(\.\.\w+)?\}")
#: `HEAD@{1}`, `@{upstream}`.
OF_GIT = re.compile(r"\{[\w. -]*\}")
#: To PowerShell these are quotes like any other.
CURLY_QUOTES = re.compile("[\u2018-\u201e]")
RUNS_LATER = re.compile(r"\$\(|`")
BACKTICKS = "it has backticks, which are not looked into; `$(…)` is"
UNCLEAR = "it is written in a way that is not understood"


class Changes(Exception):
    """A part of the line that is not known only to look, in words for the model."""


class Word(str):
    """A word without its quotes."""

    #: Nothing in it stands for something else.
    is_exact = True
    #: It may become several words, or none.
    is_split = False
    #: It may become an option.
    is_open = False
    #: It begins or ends a block of commands.
    is_brace = False

    @classmethod
    def unknown(cls, text, is_split, is_open):
        word = cls(text)
        word.is_exact, word.is_split, word.is_open = False, is_split, is_open or is_split
        return word


class Lines:
    """The commands of a line, each as its words. What one of them has another shell run is judged on
    the way, by `judge_all`. `is_elsewhere`: the shell may be PowerShell."""

    def __init__(self, text, judge_all, depth=0, is_elsewhere=False):
        if depth > MAX_DEPTH:
            raise Changes("it is nested too deeply to be sure")
        if is_elsewhere and CURLY_QUOTES.search(text):
            raise Changes(UNCLEAR)
        self.text, self.at, self.depth = text, 0, depth
        self.judge_all, self.is_elsewhere = judge_all, is_elsewhere

    def commands(self, until=None):
        found, words = [], []
        while True:
            self.skip_blanks()
            if self.at >= len(self.text):
                if until:
                    raise Changes("it is not a whole command")
                break
            char = self.text[self.at]
            if char == until:
                self.at += 1
                break
            if char == "#":
                end = self.text.find("\n", self.at)
                self.at = len(self.text) if end < 0 else end
            elif char in "\n;|&" and not self.text.startswith("&>", self.at):
                self.at += 1
                found.append(words)
                words = []
            elif char == "(":
                if words:
                    raise Changes("it defines a function, or is written in a way that is not understood")
                if self.text.startswith("((", self.at):
                    raise Changes(UNCLEAR)
                self.at += 1
                found.extend(self.commands(until=")"))
            elif char == ")":
                raise Changes(UNCLEAR)
            elif not self.redirects(words):
                words.append(self.word(words))
        found.append(words)
        return [words for words in found if words]

    def skip_blanks(self):
        while self.at < len(self.text):
            if self.text.startswith("\\\n", self.at):
                self.goes_on()
                self.at += 2
            elif self.text[self.at] in " \t\r":
                self.at += 1
            else:
                return

    def goes_on(self):
        if self.is_elsewhere:
            raise Changes("it goes on after a `\\` in the next line, which not every shell reads alike")

    def redirects(self, words):
        """Takes a redirection, if one is next; to a file it is refused."""
        found = REDIRECTION.match(self.text, self.at)
        if not found:
            return False
        self.at = found.end()
        kind = found[2]
        if kind in ("<<", "<<-"):
            raise Changes("it has a here-document, which is not looked into")
        if kind == ">(":
            raise Changes("`>(` hands what is written to another command")
        if kind == "<(":
            self.judge_all(self.inner().commands(until=")"))
            words.append(Word.unknown("/dev/fd/63", is_split=False, is_open=False))
            return True
        self.skip_blanks()
        target = self.word(words)
        if kind in ("<", "<&", "<<<"):
            return True
        if target.is_exact and (target in NOWHERE or (kind == ">&" and re.fullmatch(r"\d+-?|-", target))):
            return True
        raise Changes(f"`>` writes to {target or 'a file'}")

    def inner(self):
        """The same place in the text, one level deeper. Whoever has it gives the place back."""
        return Inner(self)

    def word(self, before=()):
        """The next word; `before` are those of the same command."""
        found, start = [], self.at
        is_exact, is_split, is_open = True, False, False
        while self.at < len(self.text):
            char = self.text[self.at]
            if char in " \t\r\n;|&()<>":
                break
            self.at += 1
            is_first = not "".join(found)
            if char == "'":
                found.append(self.until_quote())
            elif char == '"':
                text, is_known = self.quoted()
                found.append(text)
                if not is_known:
                    is_exact = False
                    is_open = is_open or (is_first and text.startswith("$"))
            elif char == "\\":
                found.append(self.escaped(self.at - 1 == start, before))
            elif char == "`":
                raise Changes(BACKTICKS)
            elif char == "$" and self.text[self.at:self.at + 1] == "'":
                self.at += 1
                found.append(self.with_escapes())
            elif char == "$":
                text = self.dollar()
                found.append(text)
                if text != "$":
                    is_exact, is_split = False, True
            elif char == "{":
                text, is_spread = self.braces(found)
                found.append(text)
                if is_spread:
                    is_exact, is_split = False, True
            else:
                found.append(char)
                if char in "*?[":
                    is_exact = False
                    # A `*` that begins it may find a file with the name of an option.
                    is_split = is_split or (is_first and char != "[")
        text = "".join(found)
        # A lone `[` is a command, and no pattern.
        if text in ("[", "[["):
            return Word(text)
        if self.text[start:self.at] in ("{", "}"):
            word = Word(text)
            word.is_brace = True
            return word
        is_split = is_split or (not is_exact and self.text[start:start + 1] == "[" and "]" in text)
        return Word(text) if is_exact else Word.unknown(text, is_split, is_open)

    def until_quote(self):
        end = self.text.find("'", self.at)
        if end < 0:
            raise Changes("a quote in it is never closed")
        text, self.at = self.text[self.at:end], end + 1
        return text

    def escaped(self, is_first, before):
        """What a `\\` outside of quotes keeps from meaning something. On a computer with Windows it is
        a part of a path instead, and what follows it means what it always does."""
        char = self.text[self.at:self.at + 1]
        self.at += 1
        if char == "\n":
            self.goes_on()
            return ""
        stands_alone = is_first and self.text[self.at:self.at + 1] in ("", " ", "\t", "\n")
        if char in ("(", ")", ";") and stands_alone and any(word in ("find", "gfind") for word in before[:8]):
            if char != ";" or any(word in FIND_RUNS for word in before):
                return char
        if char in ";|&()<>" or (self.is_elsewhere and char in ("'", '"', "`", "$", "{", "}", "#")):
            raise Changes(f"it has `\\{char}`, which not every shell reads alike; put the word in single quotes")
        return char

    def quoted(self):
        """What is within double quotes, and whether nothing in it stands for something else."""
        found, is_known = [], True
        while self.at < len(self.text):
            char = self.text[self.at]
            self.at += 1
            if char == '"':
                return "".join(found), is_known
            if char == "\\":
                next_one = self.text[self.at:self.at + 1]
                if self.is_elsewhere and next_one in ('"', "$", "`"):
                    raise Changes(f"it has `\\{next_one}`, which not every shell reads alike; use single quotes")
                if next_one == "\n":
                    self.goes_on()
                found.append("" if next_one == "\n" else next_one if next_one in '"\\$`' else "\\" + next_one)
                self.at += 1
            elif char == "`":
                raise Changes(BACKTICKS)
            elif char == "$":
                is_last = self.text[self.at:self.at + 1] in ('"', "'")
                text = "$" if is_last else self.dollar()
                is_known = is_known and text == "$"
                found.append(text)
            else:
                found.append(char)
        raise Changes("a quote in it is never closed")

    def with_escapes(self):
        """`$'a\\tb'`, of whose escapes only the plainest are read. Not a quote: `sh` ends there."""
        found = []
        while self.at < len(self.text):
            char = self.text[self.at]
            self.at += 1
            if char == "'":
                return "".join(found)
            if char == "\\":
                char = {"t": "\t", "n": "\n", "\\": "\\"}.get(self.text[self.at:self.at + 1])
                if char is None or self.is_elsewhere:
                    raise Changes(UNCLEAR)
                self.at += 1
            found.append(char)
        raise Changes("a quote in it is never closed")

    def dollar(self):
        """What a `$` stands for, in words that begin with one; a lone `$` for nothing else."""
        if self.text.startswith("((", self.at):
            return self.sum()
        if self.text.startswith("(", self.at):
            self.at += 1
            self.judge_all(self.inner().commands(until=")"))
            return "$…"
        for pattern in (IN_BRACES, VARIABLE):
            found = pattern.match(self.text, self.at)
            if found:
                self.at = found.end()
                # zsh counts out what is in these, and runs what it finds.
                if pattern is VARIABLE and self.text.startswith("[", self.at):
                    raise Changes(UNCLEAR)
                return "$" + found[0]
        if self.text[self.at:self.at + 1] in ("{", "[", '"', "'"):
            raise Changes(UNCLEAR)
        return "$"

    def sum(self):
        """`$((1 + 2))`. A name in it is refused: bash also runs what the variable holds."""
        depth, at = 0, self.at
        while at < len(self.text):
            char = self.text[at]
            depth += {"(": 1, ")": -1}.get(char, 0)
            at += 1
            if not depth:
                break
            if char not in "()+-*/% \t" and not char.isdigit():
                raise Changes("it counts with something else than plain numbers, which is not looked into")
        if depth or not self.text.startswith("))", at - 2):
            raise Changes(UNCLEAR)
        self.at = at
        return "$0"

    def braces(self, before):
        """What begins with the `{` just taken, and whether it stands for several words."""
        at = self.at - 1
        if self.text.startswith("{}", at):
            self.at += 1
            return "{}", False
        found = OF_GIT.match(self.text, at) if before and before[-1] == "@" else None
        if found:
            self.at = found.end()
            return found[0], False
        found = SPREAD.match(self.text, at)
        if found and not self.is_elsewhere:
            self.at = found.end()
            return found[0], True
        # A block of commands begins with one that stands alone.
        if not before and self.text[self.at:self.at + 1] in ("", " ", "\t", "\n"):
            return "{", False
        raise Changes("it has a block in braces, which is not looked into")


class Inner(Lines):
    def __init__(self, around):
        super().__init__(around.text, around.judge_all, around.depth + 1, around.is_elsewhere)
        self.around, self.at = around, around.at

    def commands(self, until=None):
        found = super().commands(until)
        if until:
            self.around.at = self.at
        return found


def shown(word):
    word = " ".join(word.split())
    return word if len(word) <= 60 else word[:60] + "…"
