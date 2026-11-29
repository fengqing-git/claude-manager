"""Debian formats the pin and fetch steps need: versions, control stanzas and .deb members."""

import io
import lzma
import re
import tarfile

PACKAGE_NAME = re.compile(r"[a-z0-9][a-z0-9+.-]+")
VERSION = re.compile(r"(?:[0-9]+:)?[0-9][A-Za-z0-9.+~-]*")
FILE_NAME = re.compile(r"[a-z0-9][a-z0-9+.-]+_[A-Za-z0-9.+~-]+_(?:arm64|amd64|all)\.deb")
MEMBER_LIMIT = 256 * 1024 * 1024
COPYRIGHT_LIMIT = 1024 * 1024


def _order(character):
    if character == "~":
        return -1
    if character.isalpha():
        return ord(character)
    return ord(character) + 256


def _compare_part(left, right):
    while left or right:
        left_text = re.match(r"[^0-9]*", left).group(0)
        right_text = re.match(r"[^0-9]*", right).group(0)
        for index in range(max(len(left_text), len(right_text))):
            a = _order(left_text[index]) if index < len(left_text) else 0
            b = _order(right_text[index]) if index < len(right_text) else 0
            if a != b:
                return -1 if a < b else 1
        left, right = left[len(left_text):], right[len(right_text):]
        left_number = re.match(r"[0-9]*", left).group(0)
        right_number = re.match(r"[0-9]*", right).group(0)
        a, b = int(left_number or 0), int(right_number or 0)
        if a != b:
            return -1 if a < b else 1
        left, right = left[len(left_number):], right[len(right_number):]
    return 0


def split_version(version):
    epoch, _, rest = version.rpartition(":") if ":" in version else ("0", "", version)
    upstream, _, revision = rest.rpartition("-") if "-" in rest else (rest, "", "")
    return int(epoch or 0), upstream, revision


def compare_versions(left, right):
    """dpkg's ordering: negative, zero or positive, like `dpkg --compare-versions`."""
    left_epoch, left_upstream, left_revision = split_version(left)
    right_epoch, right_upstream, right_revision = split_version(right)
    if left_epoch != right_epoch:
        return -1 if left_epoch < right_epoch else 1
    return _compare_part(left_upstream, right_upstream) or _compare_part(left_revision, right_revision)


def satisfies(version, relation, wanted):
    if relation is None:
        return True
    order = compare_versions(version, wanted)
    return {
        "<<": order < 0,
        "<=": order <= 0,
        "=": order == 0,
        ">=": order >= 0,
        ">>": order > 0,
    }[relation]


def stanzas(text):
    """Control-file paragraphs as dictionaries; continuation lines are kept."""
    for block in re.split(r"\n\s*\n", text):
        fields = {}
        name = None
        for line in block.splitlines():
            if not line or line.startswith("#"):
                continue
            if line[0] in " \t" and name:
                fields[name] += "\n" + line.strip()
                continue
            name, _, value = line.partition(":")
            name = name.strip()
            fields[name] = value.strip()
        if fields:
            yield fields


def relations(field):
    """`a (>= 1) | b, c` as [[("a", ">=", "1"), ("b", None, None)], [("c", None, None)]]."""
    groups = []
    for group in filter(None, (part.strip() for part in field.split(","))):
        alternatives = []
        for alternative in group.split("|"):
            match = re.fullmatch(
                r"\s*([a-z0-9][a-z0-9+.-]+)(?::[a-z0-9-]+)?\s*(?:\(\s*(<<|<=|=|>=|>>)\s*([^)\s]+)\s*\))?\s*(?:\[[^]]*\])?\s*",
                alternative,
            )
            if not match:
                raise ValueError("unsupported dependency: " + alternative.strip())
            alternatives.append(match.groups())
        groups.append(alternatives)
    return groups


def pool_file_name(package, version, architecture):
    """The pool's basename: the version without its epoch."""
    return "{}_{}_{}.deb".format(package, version.split(":", 1)[-1], architecture)


def ar_members(data):
    if not data.startswith(b"!<arch>\n"):
        raise ValueError("not a Debian package")
    offset = 8
    while offset + 60 <= len(data):
        header = data[offset:offset + 60]
        name = header[:16].decode("ascii").strip().rstrip("/")
        size = int(header[48:58].decode("ascii").strip())
        start = offset + 60
        if size < 0 or start + size > len(data) or size > MEMBER_LIMIT:
            raise ValueError("truncated Debian package member")
        yield name, data[start:start + size]
        offset = start + size + (size & 1)


def control_and_copyright(data):
    """The control fields, the copyright text, and where the documentation folder links to.

    Packages built from one source may ship `/usr/share/doc/<package>` as a link to a
    sibling's folder instead of their own copyright file (Debian policy 12.5).
    """
    control = None
    copyright_text = None
    doc_link = None
    for name, member in ar_members(data):
        if name.startswith("control.tar"):
            with _open_tar(name, member) as archive:
                for entry in archive:
                    if entry.isfile() and _path(entry.name) == "control" and entry.size <= COPYRIGHT_LIMIT:
                        control = archive.extractfile(entry).read()
        elif name.startswith("data.tar"):
            with _open_tar(name, member) as archive:
                for entry in archive:
                    parts = _path(entry.name).split("/")
                    if parts[:3] != ["usr", "share", "doc"] or len(parts) < 4:
                        continue
                    if len(parts) == 5 and parts[4] == "copyright" and entry.isfile():
                        if entry.size <= COPYRIGHT_LIMIT:
                            copyright_text = archive.extractfile(entry).read()
                    elif len(parts) == 4 and entry.issym():
                        doc_link = entry.linkname
    if control is None:
        raise ValueError("Debian package without a control file")
    fields = next(stanzas(control.decode("utf-8")))
    return fields, copyright_text, doc_link


def _path(name):
    return name[2:] if name.startswith("./") else name


def _open_tar(name, member):
    if name.endswith(".xz"):
        member = lzma.decompress(member, memlimit=MEMBER_LIMIT)
    elif name.endswith(".zst"):
        raise ValueError("zstd-compressed Debian packages are not supported")
    elif not name.endswith(".tar"):
        raise ValueError("unexpected Debian package member: " + name)
    return tarfile.open(fileobj=io.BytesIO(member), mode="r:")
