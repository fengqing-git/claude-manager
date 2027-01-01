"""Which commands only look: what a conversation with agy may run while it plans.

Goes after `reading.py`, as one program with it. It knows the programs people look around with, and
of each the options that do nothing else. All that is not listed here is said to change something: a
program, an option, or a word that may turn into one as the line runs. That is no wall against
somebody who wants through: it is for a model that means well.
"""

NAME = re.compile(r"[A-Za-z_][A-Za-z0-9_]*\Z")
ASSIGNED = re.compile(r"([A-Za-z_][A-Za-z0-9_]*)\+?=(.*)", re.S)
#: Variables that may stand in front of a command: they change how it speaks, not what it does.
HARMLESS_NAME = re.compile(r"(LC_[A-Z]+|LANG|LANGUAGE|TZ|COLUMNS|LINES|TERM|NO_COLOR|CLICOLOR|FORCE_COLOR)\Z")
#: And those a line may keep something in. In capitals, and in these small letters, shells and other
#: programs find what to run.
OWN_NAME = re.compile(
    r"(?!.*(path|_proxy)\Z|(aliases|argv|commands|functions|histchars|options|prompt\d?|watch)\Z)[a-z_][a-z0-9_]*\Z"
)
KEYWORDS = frozenset(("if", "then", "elif", "else", "fi", "while", "until", "do", "done", "!", "{", "}", "time"))
PROGRAM_PATH = re.compile(r"(/usr/local|/usr|/opt/homebrew)?/s?bin/[^/]+")

#: What only looks, whatever it is told.
READERS = frozenset(
    """
    : basename break cat cd cksum cmp column comm continue cut df dirname dirs du echo egrep exit expand
    expr false fgrep fmt fold free getconf getent grep groups head hexdump id jq join ls lsblk lscpu md5
    md5sum nl nproc od paste pgrep popd printenv ps pushd pwd readlink realpath return rev rgrep seq
    sha1sum sha256sum sha512sum shasum size sleep stat strings tac tail tr true type uname unexpand
    uptime vmstat w wc whereis which who whoami zcat zgrep
    """.split()
)
#: Of PowerShell, where the computer is one with Windows.
CMDLETS = re.compile(
    r"(get-(acl|alias|childitem|ciminstance|command|computerinfo|content|culture|date|filehash|host|item"
    r"|itemproperty(value)?|location|member|module|netipaddress|nettcpconnection|process|psdrive|random|service"
    r"|timezone|unique|variable|volume|winevent)|test-(connection|netconnection|path)|resolve-(dnsname|path)"
    r"|(measure|select|sort|group|compare|where)-object|select-string|out-(host|null|string)"
    r"|format-(table|list|wide)|write-(host|output)|convert(from|to)-(csv|json)|(join|split)-path|gci|gc|sls)\Z"
)
ASKS = (["--version"], ["--help"])
#: What else asks a program for its version.
ALSO_ASKS = {
    "-V": "cargo python python3 rustc ssh tmux",
    "-v": "nginx node npm perl php pnpm ruby yarn",
    "-version": "java javac",
    "version": "deno docker gh go helm kubectl npm podman terraform",
}
#: PowerShell takes `--version` for a name, and makes a file of it: elsewhere only these are asked.
PROGRAMS = frozenset(
    """
    ansible awk aws az bash bazel black brew bun bundle cargo cc clang cmake code composer conda curl dart
    deno docker dotnet eslint fd ffmpeg find flutter g++ gcc gcloud gem gh git go gradle grep helm java javac
    jest jq just kubectl make mvn mypy mysql ninja nix node npm npx nvim openssl pandoc perl php pip pip3 pnpm
    podman poetry prettier protoc psql pytest python python3 rg ruby ruff rustc rustfmt rustup sed ssh swift
    tar terraform tmux tsc turbo uv vim vite vitest wget xcodebuild yarn yq zig zsh
    """.split()
)


class Takes:
    """The options of a program that only looks with these: some stand alone, others have a value
    after them. `most`: how many files it may be told, where it writes to the next."""

    def __init__(self, alone, values=r"(?!)", most=None):
        self.alone, self.values, self.most = re.compile(alone), re.compile(values), most


#: What looks as long as it is told nothing else.
OPTIONS = {
    "diff": Takes(
        r"-[abBcdeEinNpqrstTuwy0-9]+|-[UC]\d+|--(brief|recursive|text|new-file|minimal|side-by-side|strip-trailing-cr"
        r"|report-identical-files|suppress-common-lines|no-dereference|(unified|context|color|width|exclude|label"
        r"|ignore-matching-lines)=.*|unified|context|color|ignore-(case|all-space|space-change|blank-lines"
        r"|trailing-space))",
        r"-[UCxILW]|--(exclude|label|width|ignore-matching-lines)",
    ),
    "fd": Takes(
        r"-[HIusiapgFL0lq1]+|-d\d+|-t[a-z]|-e\w+|--(hidden|no-ignore(-vcs|-parent)?|unrestricted|case-sensitive"
        r"|ignore-case|glob|regex|fixed-strings|absolute-path|list-details|follow|full-path|print0|one-file-system"
        r"|quiet|strip-cwd-prefix|(type|extension|exclude|(max|min|exact)-depth|max-results|size|color|threads"
        r"|changed-(within|before)|search-path|base-directory|owner)=.*)",
        r"-[eEtdSjc]|--(type|extension|exclude|(max|min|exact)-depth|max-results|size|color|threads"
        r"|changed-(within|before)|search-path|base-directory|owner)",
    ),
    "file": Takes(
        r"-[biIkLhNnrsSzZ0El]+|--(brief|mime(-type|-encoding)?|dereference|no-dereference|extension|keep-going"
        r"|raw|uncompress)",
        r"-[eFP]",
    ),
    "hostname": Takes(r"-[AdfiIs]+|--(fqdn|long|short|ip-address|all-ip-addresses|all-fqdns|domain)", most=0),
    "less": Takes(r"-[EeFfiIMmNnQqRrSsuUwWX]+|-x?\d+|--(no-init|quit-if-one-screen|raw-control-chars|chop-long-lines)"),
    "lsof": Takes(r"-[nPltUbOwVaR]*(i.*|s\w+:[\w,^]+)?|-[pcud].+", r"-[pcudg]|\+[dD]"),
    "more": Takes(r"-[dflpcsu]+|-\d+"),
    "rg": Takes(
        r"-[acFHhIiLlNnopPqSsUuvwxz0]*([ABCdjmM]\d+)?|-[tTgefEr].+"
        r"|--(no-)?(heading|line-number|column|filename|with-filename|hidden|ignore(-vcs|-global|-parent|-dot)?|config"
        r"|messages|mmap|unicode|trim|follow|text|pretty|multiline(-dotall)?|crlf|json|stats|byte-offset|require-git"
        r"|search-zip|binary|auto-hybrid-regex|pcre2|one-file-system)"
        r"|--(count(-matches)?|files(-with-matches|-without-match)?|type-list|null(-data)?|vimgrep|quiet"
        r"|fixed-strings|ignore-case|case-sensitive|smart-case|invert-match|word-regexp|line-regexp|only-matching"
        r"|unrestricted|passthru|debug|trace|(after-context|before-context|context|color|colors|glob|iglob|type"
        r"|type-not|type-add|max-(count|depth|columns|filesize)|sort|sortr|threads|regexp|file|encoding|engine|replace"
        r"|ignore-file|path-separator|context-separator|field-(match|context)-separator)=.*)",
        r"-[ABCdjmMtTgefEr]|--(after-context|before-context|context|color|colors|glob|iglob|type|type-not|type-add"
        r"|max-(count|depth|columns|filesize)|sort|sortr|threads|regexp|file|encoding|engine|replace|ignore-file)",
    ),
    "sort": Takes(
        r"-[bdfghiMnRrVcCmsuz]*(k[\d.,a-zA-Z]+|t.)?|--(numeric-sort|general-numeric-sort|human-numeric-sort|reverse"
        r"|unique|ignore-case|ignore-leading-blanks|version-sort|month-sort|dictionary-order|stable|zero-terminated"
        r"|check|merge|random-sort|(key|field-separator|sort|parallel|buffer-size)=.*)",
        r"-[bdfghiMnRrVcCmsuz]*[ktS]|--(key|field-separator|sort|parallel|buffer-size)",
    ),
    "ss": Takes(r"-[natuplxwe46osmiOHrb]+|--(numeric|all|listening|tcp|udp|processes|extended|summary|unix|no-header)"),
    "tree": Takes(
        r"-[aAcCdfFghilnNpqrsStuUvxDJX]+|-L\d+|--(dirsfirst|filesfirst|noreport|prune|du|gitignore|si|inodes|device"
        r"|matchdirs|ignore-case|metafirst|(charset|filelimit|timefmt|sort)=.*)",
        r"-[LPI]|--(charset|filelimit|timefmt|sort)",
    ),
    "uniq": Takes(
        r"-[cdDuiz]+|-[fsw]\d+|--(count|repeated|unique|ignore-case|zero-terminated|(all-repeated|group)(=\w+)?"
        r"|(skip-fields|skip-chars|check-chars)=\d+)",
        r"-[fsw]|--(skip-fields|skip-chars|check-chars)",
        most=1,
    ),
    "yq": Takes(
        r"-[rPCMejcNny0]+|-[op]=?\w+|-I=?\d+|--(raw-output|unwrapScalar|prettyPrint|no-colors|colors|exit-status"
        r"|null-input|no-doc|tojson|yaml-output|compact-output)(=(true|false))?"
        r"|--(output-format|input-format|indent)=\w+",
        r"-[opI]|--(output-format|input-format|indent)",
    ),
}
OPTIONS["bat"] = OPTIONS["batcat"] = Takes(
    r"-[pAnfP]+|-[rlHm].+|--(plain|number|show-all|(paging|style|color|decorations|language|line-range|theme|wrap|tabs"
    r"|file-name|highlight-line)=.*)",
    r"-[lrHm]|--(style|color|decorations|language|line-range|theme|wrap|tabs|file-name|highlight-line)",
)
OPTIONS["fdfind"] = OPTIONS["fd"]
#: `less +!rm x`.
PLUS_IS_ONE = ("less", "lsof", "more")

#: What runs another command, which is judged instead. The options are those in front of it.
WRAPPERS = {
    # On a Mac: with which kind of processor.
    "arch": Takes(r"-(arm64e?|x86_64h?|i386|32|64)", r"-arch"),
    "env": Takes(r"-[i0]+|-|--(ignore-environment|null)"),
    "ionice": Takes(r"-c\w+|-n\d|-t|--(class|classdata)=\w+|--ignore", r"-[cn]|--(class|classdata)"),
    "nice": Takes(r"-n-?\d+|-\d+|--adjustment=-?\d+", r"-n|--adjustment"),
    "stdbuf": Takes(r"-[ioe].+|--(input|output|error)=.+", r"-[ioe]"),
    "timeout": Takes(
        r"-[fpv]|-[ks].+|--(foreground|preserve-status|verbose|(kill-after|signal)=.+)", r"-[ks]|--(kill-after|signal)"
    ),
    "xargs": Takes(
        r"-[0rtx]+|-[nPLs]\d+|-[dI].+|--(null|no-run-if-empty|verbose|exit|(max-args|max-procs|max-lines|max-chars"
        r"|delimiter|arg-file)=.+)",
        r"-[nPLsdEaI]|--(max-args|max-procs|max-chars|delimiter|arg-file)",
    ),
}

GIT_READS = frozenset(
    """
    blame cat-file check-attr check-ignore cherry count-objects describe diff diff-files diff-index
    diff-tree for-each-ref grep help log ls-files ls-remote ls-tree merge-base name-rev range-diff
    rev-list rev-parse shortlog show show-branch show-ref status var version whatchanged
    """.split()
)
#: Write a file or run something. git takes the beginning of a name for the whole.
GIT_WRITES = ("exec", "ext-diff", "open-files-in-pager", "output", "textconv", "upload-pack")
#: Of these the first word decides; none at all shows what there is.
GIT_FIRST = {
    "bisect": ("log",),
    "notes": (None, "list", "show"),
    "reflog": (None, "show", "exists"),
    "stash": ("list", "show"),
    "submodule": (None, "status", "summary"),
    "worktree": ("list",),
}
#: A branch or a tag is made by nothing but its name.
GIT_LISTS = re.compile(
    r"(-a|-r|-v|-vv|-l|-n\d*|-i|--list|--all|--remotes|--verbose|--show-current|--contains|--no-contains|--merged"
    r"|--no-merged|--points-at|--sort|--format|--column|--no-column|--color|--no-color|--ignore-case)(=.*)?\Z"
)
GIT_ASKS = ("--list", "--contains", "--no-contains", "--merged", "--no-merged", "--points-at", "--show-current")
GIT_PLAIN = ("--no-pager", "-P", "--no-optional-locks", "--bare", "--literal-pathspecs")
GIT_VALUE = ("-C", "--git-dir", "--work-tree", "--namespace")
GIT_CONFIG = Takes(
    r"--(global|local|system|worktree|get|get-all|get-regexp|list|show-origin|show-scope|name-only|null|includes"
    r"|(file|type|default)=.*)|-[lz]",
    r"-f|--(file|type|default)",
)

#: Of these programs the first words that only look, whatever else they are told.
SUBCOMMANDS = {
    "cargo": ("locate-project", "read-manifest"),
    "docker": ("images", "info", "inspect", "logs", "port", "ps", "stats", "top", "version"),
    "gh": ("pr view", "pr list", "pr diff", "pr checks", "pr status", "issue view", "issue list", "issue status",
           "run view", "run list", "release view", "release list", "repo view", "repo list", "search", "auth status"),
    "kubectl": ("get", "describe", "logs", "version", "explain"),
    "npm": ("ls", "list", "view", "outdated", "why", "explain", "root", "prefix"),
    "pnpm": ("ls", "list", "why", "outdated", "root"),
    "systemctl": ("status", "show", "cat", "list-units", "list-unit-files", "is-active", "is-enabled"),
}
#: And with these options alone.
GO = {
    "doc": Takes(r"-(all|short|src|u|c|cmd)"),
    "list": Takes(r"-(m|json(=.*)?|deps|e|u|versions|test|find|f=.*|tags=.*)", r"-(f|tags)"),
    "version": Takes(r"-[mv]"),
}
JOURNALCTL = Takes(
    r"-[abefkqrxNm0-9]+|-[unpgtoSU].+|-b.+|--(no-pager|follow|reverse|all|quiet|dmesg|user|system|utc"
    r"|no-hostname|no-tail|list-boots|disk-usage|catalog|pager-end|merge|boot(=.*)?"
    r"|(unit|user-unit|lines|output|output-fields|since|until|priority|grep|identifier|field)=.*)",
    r"-[unpgtoSUF]|--(unit|user-unit|lines|output|output-fields|since|until|priority|grep|identifier|field)",
)
DATE = Takes(
    r"-[uRj]+|-I\w*|-v.+|--(utc|universal|(iso-8601|rfc-3339)(=\w+)?|rfc-(email|2822)|(date|reference)=.*)",
    r"-[drfv]|--(date|reference)",
)
CURL = Takes(
    r"-[sSLfIikvg46]+|--(silent|show-error|location|fail(-with-body)?|head|include|insecure|verbose|compressed"
    r"|no-progress-meter|ipv[46])",
    r"-[mAeH]|--(max-time|connect-timeout|retry|user-agent|referer|header)",
)
AWK = Takes(r"-F.+|-v.+=.*", r"-[Fv]")
#: It writes files, reads its program elsewhere, or runs something: `>`, `|`, `@name()`.
AWK_WRITES = re.compile(r"system|getline|[|>@]")
SED = Takes(r"-[nErsuz]+|--(quiet|silent|regexp-extended|null-data|separate|unbuffered)", r"-[nErsuz]*e|--expression")
SED_ADDRESS = r"(\d+|\$|/(\\.|[^/\\])*/I?)"
SED_PART = r"((?!(?P=by))(\\.|[^\\]))*(?P=by)"
SED_READS = re.compile(
    rf"\s*({SED_ADDRESS}(\s*,\s*[+~]?{SED_ADDRESS})?)?\s*!?\s*"
    rf"([pPdDqQ=nNhHgGx{{}}]|s(?P<by>[/|#,:@]){SED_PART}{SED_PART}[gpiI0-9]*)?\s*\Z",
    re.S,
)
TAR = Takes(
    r"-[zjJva]+|--(exclude|strip-components)=.*|--(wildcards|gzip|bzip2|xz|zstd|verbose)", r"-f|-C|--(file|exclude)"
)
FIND_ALONE = re.compile(
    r"-(a|and|o|or|not|print0?|ls|prune|quit|empty|readable|writable|executable|true|false|follow|xdev|mount|depth"
    r"|daystart|noleaf|nouser|nogroup|warn|nowarn|ignore_readdir_race|[HLPEXsx])|[()!,]"
)
FIND_VALUES = re.compile(
    r"-(i?(name|path|wholename|regex|lname)|x?type|size|[acmB](time|min)|newer([aBcm][aBcmt])?|[ac]newer"
    r"|(max|min)depth|perm|user|group|uid|gid|links|inum|samefile|regextype|fstype|used|flags|printf)"
)
COMPARED = frozenset(("-eq", "-ne", "-lt", "-le", "-gt", "-ge"))
SETS = re.compile(r"[-+][eufxv]*o?|pipefail|errexit|nounset|xtrace|noglob|verbose")
SHOPTS = re.compile(r"-[sup]+|nullglob|globstar|dotglob|failglob|nocaseglob")
READ = Takes(r"-[rs]+", r"-r?[adnNtup]")


class At:
    """Where a command stands: how deep, whether the shell may be PowerShell, and what `find` and
    `xargs` fill in with names of files."""

    def __init__(self, depth=0, is_elsewhere=False, fills=None):
        if depth > MAX_DEPTH:
            raise Changes("it is nested too deeply to be sure")
        self.depth, self.is_elsewhere, self.fills = depth, is_elsewhere, fills

    def deeper(self, fills=None):
        return At(self.depth + 1, self.is_elsewhere, fills or self.fills)


def why_it_changes(line, is_elsewhere=False):
    """None for a line that only looks, else what in it is not known to. `is_elsewhere`: it is for
    another computer, whose shell may be PowerShell."""
    try:
        judge_line(line, At(is_elsewhere=is_elsewhere))
    except Changes as reason:
        return str(reason)
    return None


def judge_line(line, at):
    def judge_all(commands):
        for words in commands:
            judge(words, at)

    judge_all(Lines(line, judge_all, at.depth, at.is_elsewhere).commands())


def judge(words, at):
    """Raises `Changes` unless this command only looks."""
    while words and words[0] in KEYWORDS:
        words = words[1:]
    if any(word.is_brace for word in words):
        raise Changes("it has a block in braces, which is not looked into")
    if words and words[0] == "for":
        judge_for(words[1:])
        return
    words = after_assignments(words)
    if not words:
        return
    first, rest = words[0], words[1:]
    if not first.is_exact:
        raise Changes("which program it runs is only known once it runs")
    name = re.split(r"[/\\]", first)[-1]
    if name != first and not PROGRAM_PATH.fullmatch(first):
        raise Changes(f"`{shown(first)}` is a program of the project's or the person's own")
    if name in READERS or asks_its_version(name, rest, at):
        return
    if name in OPTIONS:
        judge_options(name, rest, OPTIONS[name])
        if name in ("bat", "batcat") and "cache" in rest:
            raise Changes(f"`{name} cache` changes what it keeps")
    elif name in WRAPPERS:
        judge_wrapped(name, rest, at)
    elif name in SUBCOMMANDS:
        judge_subcommand(name, rest)
    elif name in SPECIAL:
        SPECIAL[name](name, rest, at)
    elif not CMDLETS.match(name.lower()):
        raise Changes(f"`{shown(name)}` is not one of the commands that are known only to look")


def asks_its_version(name, rest, at):
    if len(rest) != 1 or not rest[0].is_exact:
        return False
    if rest in ASKS:
        return not at.is_elsewhere or name in PROGRAMS
    return name in ALSO_ASKS.get(rest[0], "").split()


def not_known(name, word):
    return Changes(f"`{name}` with `{shown(word)}` is not known only to look")


def refuse_open(name, word):
    if word.is_open:
        raise Changes(
            f"`{shown(word)}` may turn into an option of `{name}` as it runs: write out what it stands for, "
            "or put it in quotes, after `--` where the command knows that"
        )


def judge_options(name, words, known):
    """The words that are no options and no values of theirs."""
    left, after = split_options(name, words, known)
    rest = after if after is not None else []
    if known.most is not None and (len(left) + len(rest) > known.most or any(word.is_split for word in rest)):
        raise Changes(f"`{name}` writes to a file it is told, or changes a name")
    return left + rest


def split_options(name, words, known, stops=False):
    """What stands beside the options, and what comes after `--`; with `stops`, all from the first word
    on that is none is the latter."""
    left, at = [], 0
    while at < len(words):
        word = words[at]
        refuse_open(name, word)
        if word == "--":
            return left, words[at + 1:]
        if len(word) < 2 or not (word[0] == "-" or (word[0] == "+" and name in PLUS_IS_ONE)):
            if stops and not known.alone.fullmatch(word):
                return left, words[at:]
            left.append(word)
        elif known.alone.fullmatch(word):
            pass
        elif known.values.fullmatch(word):
            at += 1
            if at < len(words) and words[at].is_split:
                refuse_open(name, words[at])
        else:
            raise not_known(name, word)
        at += 1
    return left, None


# --- What a line keeps, and what its shell does by itself. ---


def refuse_name(name, is_alone):
    if not HARMLESS_NAME.match(name) and not (is_alone and OWN_NAME.match(name)):
        why = "; a name in small letters is all right" if is_alone and name.isupper() else ""
        raise Changes(f"it sets {shown(name)}, which may change what runs{why}")


def after_assignments(words):
    count = 0
    while count < len(words) and ASSIGNED.match(words[count]):
        count += 1
    left = words[count:]
    for word in words[:count]:
        name, value = ASSIGNED.match(word).groups()
        if not (name == "IFS" and left[:1] == ["read"]):
            refuse_name(name, is_alone=not left)
        if RUNS_LATER.search(value):
            raise Changes(f"it keeps a command in {name}")
    return left


def judge_for(words):
    """`for name in …`; its commands come after the next `;`."""
    if not words or not words[0].is_exact or not NAME.match(words[0]) or words[1:2] not in ([], ["in"]):
        raise Changes(UNCLEAR)
    refuse_name(words[0], is_alone=True)


def refuse_names(words):
    for word in words:
        if not word.is_exact or not NAME.match(word):
            raise Changes(UNCLEAR)
        refuse_name(word, is_alone=True)


def judge_read(name, words, _at):
    refuse_names(judge_options(name, words, READ))
    refuse_names(words[at + 1] for at, word in enumerate(words[:-1]) if re.fullmatch(r"-r?a", word))


def judge_unset(_name, words, _at):
    refuse_names(words)


def judge_export(_name, words, _at):
    for word in words:
        found = ASSIGNED.match(word)
        if not word.is_exact or word == "-p" or not HARMLESS_NAME.match(found[1] if found else word):
            raise Changes(f"it sets {shown(word)} for what runs")


def judge_set(name, words, _at):
    known = SETS if name == "set" else SHOPTS
    other = next((word for word in words if not word.is_exact or not known.fullmatch(word)), None)
    if other is not None:
        raise not_known(name, other)


def judge_wait(name, words, _at):
    other = next((word for word in words if not (word == "-n" or word.isdigit())), None)
    if other is not None:
        raise not_known(name, other)


def judge_printf(name, words, _at):
    if words:
        refuse_open(name, words[0])
    if words and (words[0].startswith("-v") or any(re.search(r"%[^a-zA-Z%]*n", word) for word in words[:2])):
        raise Changes("`printf` is told to set a variable")


def judge_test(name, words, _at):
    """bash counts out what some of these compare, and runs what it finds in there."""
    ends = {"[": "]", "[[": "]]"}.get(name)
    if ends and (words.count(ends) != 1 or words[-1] != ends):
        raise Changes(UNCLEAR)
    if any(RUNS_LATER.search(word) or word in ("-v", "-R") for word in words):
        raise Changes(f"`{name}` is told of something that it would run")
    if name == "[[" and any(word in COMPARED for word in words):
        raise Changes("`[[` counts out what it compares, which is not looked into; `[` does not")


# --- Programs that need more than a list of options. ---


def judge_date(name, words, _at):
    left = judge_options(name, words, DATE)
    if any(not word.startswith("+") for word in left) and "-j" not in words:
        raise Changes("`date` can set the clock")


def judge_awk(name, words, _at):
    _, rest = split_options(name, words, AWK, stops=True)
    if not rest or not rest[0].is_exact or AWK_WRITES.search(rest[0].replace("||", "")):
        raise Changes(f"the program of `{name}` is not one that is known only to print")


def judge_sed(name, words, _at):
    left = judge_options(name, words, SED)
    scripts = [words[at + 1] for at, word in enumerate(words[:-1]) if re.fullmatch(r"-[nErsuz]*e|--expression", word)]
    for script in scripts or left[:1]:
        if not script.is_exact or not all(SED_READS.match(part) for part in re.split(r"[;\n]", script)):
            raise Changes(f"the script of `{name}` is not one that is known only to print")


def judge_curl(name, words, _at):
    kept, at = [], 0
    while at < len(words):
        word, value = words[at], words[at + 1] if at + 1 < len(words) else Word("")
        at += 2
        if word in ("-o", "--output") and value.is_exact and value in NOWHERE:
            continue
        if word in ("-w", "--write-out") and value.is_exact and not value.startswith("@") and "%output" not in value:
            continue
        kept.append(word)
        at -= 1
    for word in judge_options(name, kept, CURL):
        if "://" in word and not re.match(r"https?://", word):
            raise not_known(name, word)


def judge_tar(name, words, _at):
    first = words[0] if words else Word("")
    if not (first == "--list" or re.fullmatch(r"-?[vzjJa]*t[vzjJa]*f?", first)):
        raise Changes(f"`{name}` is only known to look with `-t`")
    archives = [value for word, value in zip(words, words[1:]) if word in (first, "-f", "--file")]
    if any(re.match(r"[^/]*:", word) for word in archives):
        raise Changes(f"`{name}` reads that from another computer")
    judge_options(name, words[1:], TAR)


def judge_unzip(name, words, _at):
    if words[:1] not in (["-l"], ["-v"], ["-Z"], ["-Z1"], ["-p"], ["-t"]):
        raise Changes(f"`{name}` is only known to look with `-l`")
    judge_options(name, words[1:], Takes(r"-q+"))


def judge_find(name, words, at):
    index = 0
    while index < len(words) and words[index][:1] not in ("-", "(", "!"):
        refuse_open(name, words[index])
        index += 1
    while index < len(words):
        word = words[index]
        refuse_open(name, word)
        index += 1
        if FIND_VALUES.fullmatch(word):
            if index < len(words) and words[index].is_split:
                refuse_open(name, words[index])
            index += 1
        elif word in FIND_RUNS:
            end = next((one for one in range(index, len(words)) if words[one] == ";"
                        or (words[one] == "+" and words[one - 1] == "{}")), None)
            if end is None:
                raise Changes(UNCLEAR)
            judge(words[index:end], at.deeper(fills="{}"))
            index = end + 1
        elif not FIND_ALONE.fullmatch(word):
            raise not_known(name, word)


def judge_wrapped(name, words, at):
    """`timeout 5 ls`, `env LANG=C ls`, `… | xargs grep x`: what they run is judged instead."""
    _, rest = split_options(name, words, WRAPPERS[name], stops=True)
    rest, fills = rest or [], None
    if name == "timeout":
        if not rest or not re.fullmatch(r"[\d.]+[smhd]?", rest[0]):
            raise Changes(UNCLEAR)
        rest = rest[1:]
    if name == "env":
        rest = env_runs(rest)
    if name == "xargs" and rest:
        fills = filled_in(words[:len(words) - len(rest)])
        if fills:
            rest = [Word.unknown(word, False, word.startswith(fills)) if fills in word else word for word in rest]
        else:
            rest = [*rest, Word.unknown("what xargs reads", True, True)]
    if rest:
        judge(rest, at.deeper(fills))


def env_runs(words):
    count = 0
    while count < len(words) and ASSIGNED.match(words[count]):
        refuse_name(ASSIGNED.match(words[count])[1], is_alone=False)
        count += 1
    return words[count:]


def filled_in(options):
    """What `xargs -I` has stand for a line."""
    found = None
    for at, word in enumerate(options):
        if word == "-I":
            found = options[at + 1] if at + 1 < len(options) else None
        elif word.startswith("-I"):
            found = Word(word[2:])
    return found


def judge_command(_name, words, at):
    if words[:1] not in (["-v"], ["-V"]):
        judge(words, at.deeper())


def judge_shell(name, words, at):
    if len(words) < 2 or words[0] not in ("-c", "-lc") or not words[1].is_exact:
        raise Changes(f"`{name}` runs a script that is not looked into")
    if at.fills and at.fills in words[1]:
        raise Changes(f"the names of files become a part of what `{name}` runs; hand them over as `$1`")
    # Which shell it is now, the line says.
    judge_line(words[1], At(at.depth + 1))


def judge_git(_name, words, _at):
    index = 0
    while index < len(words) and words[index].startswith("-"):
        word = words[index]
        refuse_open("git", word)
        if word in ("--version", "--help", "--exec-path", "--html-path", "--man-path"):
            return
        value = words[index + 1] if index + 1 < len(words) else Word("")
        if word in GIT_VALUE and not value.is_split:
            index += 2
        elif word in GIT_PLAIN or word.startswith(("--git-dir=", "--work-tree=")):
            index += 1
        elif word == "-c" and value.is_exact and re.match(r"(color|core\.quotepath|column|log)\b", value):
            index += 2
        else:
            raise Changes(f"`git {shown(word)}` can change what git runs")
    if index >= len(words):
        return
    command, rest = words[index], words[index + 1:]
    options = rest[:rest.index("--")] if "--" in rest else rest
    for word in [command, *options]:
        refuse_open("git", word)
        if writes(command, word):
            raise Changes(f"`git {shown(command)} {shown(word)}` can write a file or run something else")
    if not git_looks(command, rest):
        raise Changes(f"`git {shown(' '.join([command, *rest[:1]]))}` is not one of git's commands that only look")


def writes(command, word):
    if word.startswith("--"):
        name = word[2:].partition("=")[0]
        return name not in ("", "text") and any(one.startswith(name) or name.startswith(one) for one in GIT_WRITES)
    # `ext::…` is a command that would be asked.
    return re.match(r"-\w*O", word) is not None or (command in ("ls-remote", "remote") and "::" in word)


def git_looks(command, rest):
    first = rest[0] if rest else None
    if command in GIT_READS:
        return True
    if command == "config":
        # After the first name all is a value, `--list` too.
        _, left = split_options("git config", rest, GIT_CONFIG, stops=True)
        told = rest[:len(rest) - len(left or [])]
        if any(word.startswith(("--get", "--list", "-l")) for word in told):
            return True
        return bool(left) and (left[0] in ("get", "list") or (len(left) == 1 and "." in left[0]))
    if command == "remote":
        return rest in ([], ["-v"], ["--verbose"]) or first in ("show", "get-url")
    if command == "reflog" and first is not None and first.startswith("-"):
        return True
    if command in GIT_FIRST:
        return first in GIT_FIRST[command]
    if command in ("branch", "tag"):
        # `git branch -l name` made one, once.
        asks = any(word.partition("=")[0] in GIT_ASKS or (word == "-l" and command == "tag") for word in rest)
        return all(GIT_LISTS.match(word) or (asks and not word.startswith("-")) for word in rest)
    return False


def judge_subcommand(name, words):
    if name == "systemctl":
        while words[:1] in (["--user"], ["--no-pager"], ["--system"]):
            words = words[1:]
    said = " ".join(words[:2])
    if any(not word.is_exact for word in words[:1]) or not any(
        said == one or said.startswith(f"{one} ") for one in SUBCOMMANDS[name]
    ):
        raise Changes(f"`{name} {shown(said)}` is not known only to look")
    if name == "gh" and any(word in ("-w", "--web") for word in words):
        raise Changes("`gh` is told to open a browser")


def judge_go(name, words, _at):
    first = words[0] if words else Word("")
    if first == "env" and all(re.fullmatch(r"[A-Z0-9_]+", word) for word in words[1:]):
        return
    if not first.is_exact or first not in GO:
        raise not_known(name, first)
    judge_options(f"go {first}", words[1:], GO[first])


def judge_journal(name, words, _at):
    judge_options(name, words, JOURNALCTL)


SPECIAL = {
    "[": judge_test,
    "[[": judge_test,
    "awk": judge_awk,
    "bash": judge_shell,
    "builtin": judge_command,
    "command": judge_command,
    "curl": judge_curl,
    "dash": judge_shell,
    "date": judge_date,
    "export": judge_export,
    "find": judge_find,
    "gawk": judge_awk,
    "gfind": judge_find,
    "git": judge_git,
    "go": judge_go,
    "gsed": judge_sed,
    "journalctl": judge_journal,
    "mawk": judge_awk,
    "printf": judge_printf,
    "read": judge_read,
    "sed": judge_sed,
    "set": judge_set,
    "sh": judge_shell,
    "shopt": judge_set,
    "tar": judge_tar,
    "test": judge_test,
    "unset": judge_unset,
    "unzip": judge_unzip,
    "wait": judge_wait,
    "zsh": judge_shell,
}
