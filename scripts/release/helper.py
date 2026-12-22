"""JSON, base64, digest and file checks for release.sh and scripts/release/linux-image.sh.

Python's standard library only; run as `python3 -I helper.py <command> <arguments>`. The signed
documents and their encoding are described in docs/release.md.
"""

import base64
import hashlib
import json
import os
import re
import stat
import sys
import tarfile
import tempfile
from datetime import datetime

SEMVER = re.compile(r"(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})\.(0|[1-9][0-9]{0,8})")
IMAGE_VERSION = re.compile(r"[0-9]{8}-[0-9]{1,8}")
SPKI = bytes.fromhex("302a300506032b6570032100")
PLATFORMS = ("macos-arm64", "windows-x64")
ARTIFACT_SUFFIX = {"macos-arm64": "macos-arm64.zip", "windows-x64": "windows-x64-setup.exe"}
IMAGE_ARCH = {"macos-arm64": "arm64", "windows-x64": "amd64"}
FILE_NAME = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9._-]{0,127}")
LANGUAGES = ("zh-TW", "zh-CN", "en")
HEADINGS = {"zh-TW": "繁體中文", "zh-CN": "简体中文", "en": "English"}
NOTES_LIMIT = 8000
RELEASE_FIELDS = {"typ", "v", "version", "platform", "file", "size", "sha256", "createdAt"}
COMPONENTS_FIELDS = {"v", "typ", "platform", "version", "components", "issuedAt"}
ASSET_LIMIT = 2 << 30
PATCH_FIELDS = ("from", "file", "size", "sha256")
PATCH_SUFFIX = {"macos-arm64": "macos-arm64-from-{}.cmpatch", "windows-x64": "windows-x64-from-{}-patch.exe"}
# The most patches a pointer may list (the app ignores longer lists), and how many of the newest
# published versions release.sh makes patches from (scripts/release/patches.sh says the same).
MAX_PATCHES = 5
PATCH_SOURCES = 3
# What makes and checks a platform's patches (scripts/release/patches.sh): files, and folders whole.
PATCH_TOOLS = ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "crates/cm-patch",
               "scripts/release/patches.sh", "scripts/release/macos.sh", "scripts/release/lib.sh",
               "scripts/release/helper.py")
WINDOWS_PATCH_TOOLS = ("scripts/windows/patch_package.py", "scripts/windows/package.py",
                       "scripts/windows/installer.nsi", "scripts/windows/installer-text.nsh",
                       "scripts/windows/wait-for-folder.ps1", "scripts/windows/release-public-key.bin",
                       "apps/desktop/src-tauri/icons/icon.ico")
IMAGE_LIMIT = 4 << 30
DISK_ENTRY = "disk.raw"


class Failure(Exception):
    pass


def fail(message):
    raise Failure(message)


def version(text):
    match = SEMVER.fullmatch(text) if isinstance(text, str) else None
    if not match:
        fail(f"{text!r} is not a MAJOR.MINOR.PATCH version")
    return tuple(int(part) for part in match.groups())


def hex_digest(text, length):
    return isinstance(text, str) and re.fullmatch(f"[0-9a-f]{{{length}}}", text) is not None


def is_count(value):
    return type(value) is int and value > 0


def rfc3339(text):
    if not isinstance(text, str) or not re.fullmatch(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(\.\d+)?(Z|[+-]\d\d:\d\d)", text):
        return False
    try:
        return datetime.fromisoformat(text.replace("Z", "+00:00")).tzinfo is not None
    except ValueError:
        return False


def decode(text):
    if not isinstance(text, str) or not re.fullmatch(r"[A-Za-z0-9_-]*", text):
        fail("a signed document is not base64url")
    return base64.urlsafe_b64decode(text + "=" * (-len(text) % 4))


def encode(data):
    return base64.urlsafe_b64encode(data).rstrip(b"=").decode()


def canonical(document):
    """The payload bytes that get signed: compact JSON, UTF-8, nothing escaped that need not be."""
    return json.dumps(document, separators=(",", ":"), ensure_ascii=False).encode("utf-8")


def key_id(raw):
    return hashlib.sha256(raw).hexdigest()[:16]


def trusted(text):
    keys = {}
    for entry in re.split(r"[\n,;]", text):
        entry = entry.split("#", 1)[0].strip()
        if not entry:
            continue
        parts = re.split(r"[\s:=]+", entry)
        if len(parts) != 2:
            fail(f"unreadable release key entry {entry!r}")
        named, raw = parts[0], decode(parts[1])
        if len(raw) != 32:
            fail(f"release key {named} is not a 32-byte Ed25519 key")
        if key_id(raw) != named:
            fail(f"release key {named} has the id {key_id(raw)}")
        keys[named] = raw
    if not keys:
        fail("no release keys are trusted")
    return keys


def digests(path):
    sha256, sha512 = hashlib.sha256(), hashlib.sha512()
    with open(path, "rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            sha256.update(block)
            sha512.update(block)
    return sha256.hexdigest(), sha512.hexdigest()


def load(path):
    try:
        with open(path, "rb") as stream:
            return json.loads(stream.read())
    except (OSError, ValueError) as error:
        fail(f"{path} is not readable JSON: {error}")


def write(path, data):
    with open(path, "wb") as stream:
        stream.write(data)


def replace(path, text):
    folder = os.path.dirname(path)
    handle, temporary = tempfile.mkstemp(dir=folder, prefix=".release-")
    try:
        with os.fdopen(handle, "w", encoding="utf-8") as stream:
            stream.write(text)
        os.chmod(temporary, os.stat(path).st_mode & 0o7777)
        os.replace(temporary, path)
    except BaseException:
        os.unlink(temporary)
        raise


# ---- the version in Cargo.toml and package.json ----


def workspace_version(path):
    text = open(path, encoding="utf-8").read()
    section = re.search(r"^\[workspace\.package\]\n(.*?)(?=^\[|\Z)", text, re.M | re.S)
    if not section:
        fail("Cargo.toml has no [workspace.package]")
    match = re.search(r'^version = "([^"]*)"$', section.group(1), re.M)
    if not match:
        fail("Cargo.toml's [workspace.package] has no version")
    start = section.start(1)
    return text, start + match.start(1), start + match.end(1), match.group(1)


def package_version(path):
    text = open(path, encoding="utf-8").read()
    match = re.search(r'^  "version": "([^"]*)",$', text, re.M)
    if not match or json.loads(text).get("version") != match.group(1):
        fail(f"{path} has no top-level version line")
    return text, match.start(1), match.end(1), match.group(1)


def files(root):
    return (os.path.join(root, "Cargo.toml"), os.path.join(root, "apps/desktop/package.json"))


def current(root):
    cargo, package = files(root)
    found = workspace_version(cargo)[3], package_version(package)[3]
    if found[0] != found[1]:
        fail(f"Cargo.toml says {found[0]} but package.json says {found[1]}")
    version(found[0])
    print(found[0])


def following(now, spec):
    major, minor, patch = version(now)
    if spec == "patch":
        result = (major, minor, patch + 1)
    elif spec == "minor":
        result = (major, minor + 1, 0)
    elif spec == "major":
        result = (major + 1, 0, 0)
    else:
        result = version(spec)
        if result < (major, minor, patch):
            fail(f"{spec} is older than the current version {now}")
    print(".".join(map(str, result)))


def set_version(root, new):
    version(new)
    for path, read in zip(files(root), (workspace_version, package_version)):
        text, start, end, _ = read(path)
        replace(path, text[:start] + new + text[end:])
        if read(path)[3] != new:
            fail(f"could not set the version in {path}")


def older(earlier, later):
    if not version(earlier) < version(later):
        fail(f"{later} is not newer than {earlier}")


# ---- keys and signed documents ----


def private_file(path, what, root):
    try:
        info = os.lstat(path)
    except OSError:
        fail(f"{what} is missing: {path}")
    if not stat.S_ISREG(info.st_mode):
        fail(f"{what} is missing: {path}")
    if info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) not in (0o600, 0o400):
        fail(f"{what} must be owned by you with mode 600: {path}")
    folder = os.path.realpath(os.path.dirname(os.path.abspath(path))) + os.sep
    if folder.startswith(os.path.realpath(root) + os.sep):
        fail(f"{what} must stay outside the repository: {path}")


def envelope(payload_path, signature_path, signer, out):
    with open(signature_path, "rb") as stream:
        signature = stream.read()
    if len(signature) != 64:
        fail("the signature is not 64 bytes")
    with open(payload_path, "rb") as stream:
        payload = stream.read()
    document = {"payload": encode(payload), "signature": encode(signature), "keyId": signer}
    with open(out, "w", encoding="utf-8") as stream:
        stream.write(json.dumps(document) + "\n")


def unpack(path, payload_out, signature_out):
    document = load(path)
    if (not isinstance(document, dict) or set(document) != {"payload", "signature", "keyId"}
            or not all(isinstance(value, str) for value in document.values())):
        fail(f"{path} is not a signed release document")
    signature = decode(document["signature"])
    if len(signature) != 64:
        fail(f"{path} has no Ed25519 signature")
    write(payload_out, decode(document["payload"]))
    write(signature_out, signature)
    print(document["keyId"])


def public_der(keys, wanted, out):
    found = trusted(keys)
    if wanted not in found:
        fail(f"signed with {wanted}, which is not a trusted release key")
    write(out, SPKI + found[wanted])


def signer(der_path, keys):
    with open(der_path, "rb") as stream:
        der = stream.read()
    if len(der) != 44 or der[:12] != SPKI:
        fail("the release signing key is not an Ed25519 key")
    raw = der[12:]
    if trusted(keys).get(key_id(raw)) != raw:
        fail(f"the release signing key ({key_id(raw)}) is not one of the keys the app trusts")
    print(key_id(raw), encode(raw))


# ---- app releases ----


def artifact_name(text, platform):
    return f"Claude-Manager-{text}-{ARTIFACT_SUFFIX[platform]}"


def payload(text, platform, artifact, created, out):
    version(text)
    name = os.path.basename(artifact)
    if platform not in PLATFORMS or not FILE_NAME.fullmatch(name):
        fail(f"unexpected platform or file name: {platform} {name}")
    if not rfc3339(created):
        fail(f"{created!r} is not an RFC 3339 time")
    document = {"typ": "release", "v": 1, "version": text, "platform": platform, "file": name,
                "size": os.path.getsize(artifact), "sha256": digests(artifact)[0], "createdAt": created}
    write(out, canonical(document))


def check_payload(path, text, platform, artifact):
    document = load(path)
    if not isinstance(document, dict) or set(document) != RELEASE_FIELDS:
        fail(f"the release document of {artifact} has unexpected fields")
    size, digest = os.path.getsize(artifact), digests(artifact)[0]
    expected = {"typ": "release", "version": text, "platform": platform,
                "file": os.path.basename(artifact), "size": size, "sha256": digest}
    for field, value in expected.items():
        if document[field] != value or type(document[field]) is not type(value):
            fail(f"the release document of {artifact} has {field}={document[field]!r}, not {value!r}")
    if document["v"] != 1 or type(document["v"]) is not int:
        fail("the release document has another version")
    if not rfc3339(document["createdAt"]):
        fail("the release document's createdAt is not an RFC 3339 time")
    print(size, digest)


def checked_notes(document, origin="the notes"):
    if not isinstance(document, dict) or not document or set(document) - set(LANGUAGES):
        fail(f"{origin} must be an object with zh-TW, zh-CN and/or en")
    for language, text in document.items():
        if not isinstance(text, str) or not text.strip() or len(text) > NOTES_LIMIT:
            fail(f"the {language} notes must be text of at most {NOTES_LIMIT} characters")
        if any((ord(char) < 32 and char not in "\n\t") or 127 <= ord(char) < 160 for char in text):
            fail(f"the {language} notes must be plain text without control characters")
    return {language: document[language] for language in LANGUAGES if language in document}


def notes(path, out):
    document = checked_notes(load(path), path)
    with open(out, "w", encoding="utf-8") as stream:
        stream.write(json.dumps(document, ensure_ascii=False, indent=2) + "\n")
    print(", ".join(document))


def languages(path):
    print(", ".join(language for language in LANGUAGES if language in load(path)))


def patch_file(text, platform, source):
    return f"Claude-Manager-{text}-{PATCH_SUFFIX[platform].format(source)}"


def patch_name(text, platform, source):
    """The one name the patch from `source` to `text` has on `platform`."""
    if platform not in PLATFORMS:
        fail(f"unexpected platform {platform!r}")
    if not version(source) < version(text):
        fail(f"a patch to {text} must be from an older version, not {source}")
    print(patch_file(text, platform, source))


def checked_patches(listed, text, platform, limit):
    """A pointer's patches as the app checks them: 1 to MAX_PATCHES, each from a distinct version
    older than `text`, named for it on `platform`, at most `limit` bytes."""
    origin = f"the pointer's patches for {platform}"
    if platform not in PLATFORMS:
        fail(f"unexpected platform {platform!r}")
    if not isinstance(listed, list) or not 1 <= len(listed) <= MAX_PATCHES:
        fail(f"{origin} must be a list of 1 to {MAX_PATCHES} patches")
    checked, seen = [], set()
    for patch in listed:
        if not isinstance(patch, dict) or set(patch) != set(PATCH_FIELDS):
            fail(f"{origin} hold an entry with unexpected fields")
        source = version(patch["from"])
        if source >= version(text) or source in seen:
            fail(f"{origin} list {patch['from']!r} twice, or it is not older than {text}")
        seen.add(source)
        if patch["file"] != patch_file(text, platform, patch["from"]):
            fail(f"{origin} name the file {patch['file']!r}")
        if not is_count(patch["size"]) or patch["size"] > limit:
            fail(f"{origin} hold the size {patch['size']!r}")
        if not hex_digest(patch["sha256"], 64):
            fail(f"{origin} hold an entry without a SHA-256")
        checked.append({field: patch[field] for field in PATCH_FIELDS})
    return checked


def patch_list(text, platform, lines_path, out):
    """The patches made for a release, from `<from> <file> <size> <sha256>` lines, as the JSON
    list `pointer` takes."""
    version(text)
    listed = []
    with open(lines_path, encoding="utf-8") as stream:
        for line in stream:
            parts = line.split()
            if len(parts) != 4 or not re.fullmatch(r"[0-9]{1,12}", parts[2]):
                fail(f"unreadable patch line {line.strip()!r}")
            listed.append(dict(zip(PATCH_FIELDS, (parts[0], parts[1], int(parts[2]), parts[3]))))
    write(out, canonical(checked_patches(listed, text, platform, ASSET_LIMIT)))


def patch_recipe(root, platform, stand_in):
    """A digest of what makes and checks the platform's patches; those of stand-ins (`stand_in` 1),
    whose signer is not checked, get another one."""
    if platform not in PLATFORMS or stand_in not in ("0", "1"):
        fail(f"unexpected platform or kind of patch: {platform} {stand_in}")
    recipe = hashlib.sha256(f"{platform} {stand_in}\n".encode())
    for name in PATCH_TOOLS + (WINDOWS_PATCH_TOOLS if platform == "windows-x64" else ()):
        top, found = os.path.join(root, name), []
        for folder, folders, names in os.walk(top):
            folders[:] = [entry for entry in folders if entry != "__pycache__"]
            found += [os.path.join(folder, entry) for entry in names if entry != ".DS_Store"]
        if not found and not os.path.isfile(top):
            fail(f"{name}, which makes the patches, is missing")
        for path in sorted(found or [top]):
            recipe.update(f"{os.path.relpath(path, root)} {digests(path)[0]}\n".encode())
    print(recipe.hexdigest())


def patch_document(patch, platform, source, text, made_from, leads_to, recipe, checked):
    """What a patch was made from, leads to and was checked with. `made_from` and `leads_to` are the
    two versions' artifacts as `<file> <size> <sha256>`."""
    def artifact(line):
        name, size, digest = line.split()
        return {"file": name, "size": int(size), "sha256": digest}

    return {"typ": "checked-patch", "v": 1, "platform": platform, "from": source, "version": text,
            "file": os.path.basename(patch), "size": os.path.getsize(patch), "sha256": digests(patch)[0],
            "source": artifact(made_from), "target": artifact(leads_to), "recipe": recipe, "checkedAt": checked}


def patch_record(patch, platform, source, text, made_from, leads_to, recipe, checked, out):
    """The payload of a patch's record, written once the patch has passed every check."""
    if not rfc3339(checked):
        fail(f"{checked!r} is not an RFC 3339 time")
    write(out, canonical(patch_document(patch, platform, source, text, made_from, leads_to, recipe, checked)))


def patch_fits(path, patch, platform, source, text, made_from, leads_to, recipe):
    """Whether the patch an earlier run checked is the one this run would make: `fits <size> <sha256>
    <checkedAt>` when its record's payload `path` says nothing else, or `differs <why>`."""
    record = load(path)
    checked = record.get("checkedAt") if isinstance(record, dict) else None
    now = patch_document(patch, platform, source, text, made_from, leads_to, recipe, checked)
    if rfc3339(checked) and record == now:
        print("fits", now["size"], now["sha256"], checked)
        return
    reasons = {"typ": "its record is of another kind",
               "source": f"the published {source} is not the file it was made from",
               "target": f"{text} was built again since",
               "recipe": "what makes and checks patches has changed since",
               "size": "its size is not the one that was checked",
               "sha256": "its SHA-256 is not the one that was checked"}
    found = [why for field, why in reasons.items() if not isinstance(record, dict) or record.get(field) != now[field]]
    print("differs", "; ".join(found) or "its record does not describe it")


def pointer(release_path, notes_path, *rest):
    """latest-<platform>.json's payload: the release document as `latest`, with the notes and the
    patches. `pointer <release> <notes or -> [<patches or ->] <out>`."""
    if len(rest) not in (1, 2):
        fail("pointer takes <release> <notes or -> [<patches or ->] <out>")
    patches_path, out = rest if len(rest) == 2 else ("-", rest[0])
    release = load(release_path)
    if not isinstance(release, dict) or set(release) != RELEASE_FIELDS or release["typ"] != "release":
        fail(f"{release_path} is not a release document")
    document = {"v": 1, "typ": "latest"}
    for field in ("version", "platform", "file", "size", "sha256", "createdAt"):
        document[field] = release[field]
    if notes_path != "-":
        document["notes"] = checked_notes(load(notes_path), notes_path)
    if patches_path != "-":
        document["patches"] = checked_patches(load(patches_path), release["version"], release["platform"],
                                              min(ASSET_LIMIT, release["size"]))
    write(out, canonical(document))


def checked_pointer(path, platform):
    """A pointer's payload, checked the way the app checks it."""
    document = load(path)
    if (not isinstance(document, dict)
            or not RELEASE_FIELDS <= set(document) <= RELEASE_FIELDS | {"notes", "patches"}):
        fail(f"the pointer for {platform} has unexpected fields")
    if document["v"] != 1 or type(document["v"]) is not int or document["typ"] != "latest":
        fail(f"the pointer for {platform} is not a v1 latest document")
    version(document["version"])
    if document["platform"] != platform:
        fail(f"the pointer for {platform} is for {document['platform']!r}")
    if document["file"] != artifact_name(document["version"], platform):
        fail(f"the pointer for {platform} names the file {document['file']!r}")
    if not is_count(document["size"]) or document["size"] > ASSET_LIMIT:
        fail(f"the pointer for {platform} has the size {document['size']!r}")
    if not hex_digest(document["sha256"], 64):
        fail(f"the pointer for {platform} has no SHA-256")
    if not rfc3339(document["createdAt"]):
        fail(f"the pointer for {platform} has no RFC 3339 createdAt")
    if "notes" in document:
        checked_notes(document["notes"], f"the pointer's notes for {platform}")
    if "patches" in document:
        # The app ignores every patch when one is larger than the whole release.
        checked_patches(document["patches"], document["version"], platform, document["size"])
    return document


def pointer_facts(path, platform, notes_path=None):
    """Checks a pointer's payload the way the app does; prints version, file, size and sha256."""
    document = checked_pointer(path, platform)
    if notes_path is not None:
        wanted = None if notes_path == "-" else checked_notes(load(notes_path), notes_path)
        if document.get("notes") != wanted:
            fail(f"the pointer for {platform} carries other notes")
    print(document["version"], document["file"], document["size"], document["sha256"])


def pointer_patches(path, platform):
    """Checks a pointer's payload like pointer-facts; prints `<from> <file> <size> <sha256>` for
    each of its patches."""
    for patch in checked_pointer(path, platform).get("patches", []):
        print(patch["from"], patch["file"], patch["size"], patch["sha256"])


def patch_tags(since, text, *tags):
    """The app releases' tags v<version> from `since` (- for none) up to, not including, `text`;
    newest first. Other tags are left out."""
    top = version(text)
    if since == "-":
        return
    bottom, found = version(since), {}
    for tag in tags:
        match = SEMVER.fullmatch(tag[1:]) if tag.startswith("v") else None
        if match:
            found[tuple(int(part) for part in match.groups())] = tag
    for item in sorted(found, reverse=True):
        if bottom <= item < top:
            print(found[item])


def patch_sources(since, text, *candidates):
    """The newest PATCH_SOURCES distinct versions among `candidates` from `since` (- for none) up
    to, not including, `text`; newest first."""
    top = version(text)
    if since == "-":
        return
    bottom = version(since)
    found = sorted({version(candidate) for candidate in candidates}, reverse=True)
    for item in [item for item in found if bottom <= item < top][:PATCH_SOURCES]:
        print(".".join(map(str, item)))


def body(notes_path, text, out):
    """The GitHub release text: one section per language."""
    version(text)
    sections = []
    if notes_path != "-":
        for language, notes_text in checked_notes(load(notes_path), notes_path).items():
            sections.append(f"## {HEADINGS[language]}\n\n{notes_text.strip()}\n")
    else:
        sections.append(f"Claude Manager {text}\n")
    with open(out, "w", encoding="utf-8") as stream:
        stream.write("\n".join(sections))


# ---- GitHub ----


def file_facts(path):
    print(os.path.getsize(path), digests(path)[0])


def release_state(path, commit):
    """From `gh api releases --jq` lines for one tag: none, or one draft at the same commit."""
    with open(path, encoding="utf-8") as stream:
        found = [json.loads(line) for line in stream if line.strip()]
    if not found:
        print("none")
        return
    if len(found) > 1:
        fail(f"{len(found)} releases already use this tag; delete the extra drafts on GitHub")
    release = found[0]
    if release.get("draft") is not True:
        fail(f"this version is already released on GitHub: {release.get('html_url')}")
    if commit != "-" and release.get("target_commitish") != commit:
        fail(f"a draft of this release targets {release.get('target_commitish')!r}, not {commit}; "
             f"delete it on GitHub first: {release.get('html_url')}")
    print("draft")


def check_release(path, expected_path, state, commit):
    """Compares `gh release view --json assets,isDraft,targetCommitish` with the files sent."""
    release = load(path)
    expected = {}
    with open(expected_path, encoding="utf-8") as stream:
        for line in stream:
            name, size, digest = line.split()
            expected[name] = (int(size), digest)
    assets = release.get("assets") if isinstance(release, dict) else None
    if not isinstance(assets, list):
        fail("GitHub lists no assets")
    names = [asset.get("name") for asset in assets]
    if len(set(names)) != len(names) or set(names) != set(expected):
        missing = sorted(set(expected) - set(names))
        extra = sorted(set(names) - set(expected))
        fail(f"the release's files differ: missing {missing}, unexpected {extra}")
    for asset in assets:
        size, digest = expected[asset["name"]]
        if asset.get("state") != "uploaded":
            fail(f"{asset['name']} is {asset.get('state')!r} on GitHub, not uploaded")
        if asset.get("size") != size:
            fail(f"{asset['name']} is {asset.get('size')!r} bytes on GitHub, not {size}")
        if asset.get("digest") != "sha256:" + digest:
            fail(f"{asset['name']} has the digest {asset.get('digest')!r} on GitHub, not sha256:{digest}")
    if release.get("isDraft") is not (state == "draft"):
        fail(f"the release is {'a draft' if release.get('isDraft') else 'published'}, not {state}")
    if commit != "-" and release.get("targetCommitish") != commit:
        fail(f"the release targets {release.get('targetCommitish')!r}, not {commit}")


# ---- Linux images ----


def pin(path, arch):
    """The Debian image a scripts/linux-packages lock is pinned to."""
    lock = load(path)
    image = lock.get("image") if isinstance(lock, dict) else None
    if not isinstance(image, dict) or lock.get("arch") != arch:
        fail(f"{path} is not the {arch} package lock")
    release = lock.get("release")
    name = image.get("name")
    if not isinstance(release, str) or not re.fullmatch(r"[a-z]+", release):
        fail(f"{path} names no Debian release")
    if not isinstance(name, str) or not re.fullmatch(rf"debian-[0-9]+-genericcloud-{arch}", name):
        fail(f"{path} names the image {name!r}")
    if not isinstance(image.get("version"), str) or not IMAGE_VERSION.fullmatch(image["version"]):
        fail(f"{path} has the image version {image.get('version')!r}")
    if not hex_digest(image.get("manifest_sha512"), 128):
        fail(f"{path} has no image manifest SHA-512")
    print(release, name, image["version"], image["manifest_sha512"])


def sums(path, name):
    """The SHA-512 Debian's SHA512SUMS gives for exactly `name`."""
    found = set()
    with open(path, encoding="utf-8") as stream:
        for line in stream:
            match = re.fullmatch(r"([0-9a-f]{128}) [ *](\S+)\n?", line)
            if match and match.group(2) == name:
                found.add(match.group(1))
    if len(found) != 1:
        fail(f"SHA512SUMS lists {len(found)} digests for {name}")
    print(found.pop())


def file_digests(path):
    sha256, sha512 = digests(path)
    print(os.path.getsize(path), sha256, sha512)


def raw_sha512(archive):
    """SHA-512 and size of the archive's top-level disk.raw, read as the app extracts it."""
    digest, size, seen = hashlib.sha512(), 0, False
    try:
        with tarfile.open(archive, mode="r|xz") as stream:
            for member in stream:
                name = member.name[2:] if member.name.startswith("./") else member.name
                if name != DISK_ENTRY:
                    continue
                if seen or not member.isreg():
                    fail(f"{archive} holds more than one disk.raw, or one that is not a file")
                seen = True
                reader = stream.extractfile(member)
                for block in iter(lambda: reader.read(1 << 20), b""):
                    digest.update(block)
                    size += len(block)
    except (tarfile.TarError, OSError, EOFError) as error:
        fail(f"{archive} is not a readable tar.xz: {error}")
    if not seen:
        fail(f"{archive} holds no disk.raw")
    print(digest.hexdigest(), size)


def components(platform, text, image_version, release, image_name, url, size, sha512, raw, issued, out):
    """components-<platform>.json's payload: the server's manifest, typed `components`."""
    if platform not in PLATFORMS or not IMAGE_VERSION.fullmatch(text) or not IMAGE_VERSION.fullmatch(image_version):
        fail(f"unexpected platform or version: {platform} {text} {image_version}")
    if not rfc3339(issued):
        fail(f"{issued!r} is not an RFC 3339 time")
    component = {"id": "linux-base", "kind": "linux-image", "version": image_version, "url": url,
                 "size": int(size), "sha512": sha512, "rawSha512": raw, "archive": "tar.xz",
                 "release": release, "imageName": image_name}
    document = {"v": 1, "typ": "components", "platform": platform, "version": text,
                "components": [component], "issuedAt": issued}
    write(out, canonical(document))


def components_image(path, platform, text):
    """The Linux image of a components manifest, checked the way the app checks it."""
    document = load(path)
    if not isinstance(document, dict) or set(document) != COMPONENTS_FIELDS:
        fail(f"the {platform} manifest has unexpected fields")
    if document["v"] != 1 or type(document["v"]) is not int or document["typ"] != "components":
        fail(f"the {platform} manifest is not a v1 components document")
    if document["platform"] != platform or document["version"] != text:
        fail(f"the {platform} manifest is for {document['platform']!r} {document['version']!r}")
    if not rfc3339(document["issuedAt"]):
        fail(f"the {platform} manifest has no RFC 3339 issuedAt")
    listed = document["components"] if isinstance(document["components"], list) else []
    images = [item for item in listed if isinstance(item, dict) and item.get("kind") == "linux-image"]
    if len(images) != 1:
        fail(f"the {platform} manifest lists {len(images)} Linux images")
    image = images[0]
    if not isinstance(image.get("id"), str) or not IMAGE_VERSION.fullmatch(str(image.get("version"))):
        fail(f"the {platform} image has the version {image.get('version')!r}")
    if not isinstance(image.get("url"), str) or not re.fullmatch(r"https://[^/@\s]+/\S+", image["url"]):
        fail(f"the {platform} image's URL is {image.get('url')!r}")
    if not is_count(image.get("size")) or image["size"] > IMAGE_LIMIT:
        fail(f"the {platform} image's size is {image.get('size')!r}")
    if not hex_digest(image.get("sha512"), 128) or not hex_digest(image.get("rawSha512"), 128):
        fail(f"the {platform} image lacks its SHA-512 digests")
    return image


def check_components(path, platform, text, url, size, sha512, raw):
    """Checks a components manifest the way the app does, and that it names these bytes."""
    image = components_image(path, platform, text)
    wanted = {"url": url, "size": int(size), "sha512": sha512, "rawSha512": raw}
    for field, value in wanted.items():
        if image[field] != value:
            fail(f"the {platform} image has {field}={image[field]!r}, not {value!r}")
    print(image["version"], image["url"])


def pinned_components(path, platform, text, releases):
    """A published manifest for the pinned image: the image is exactly that version, in that
    version's release of `releases`. Prints the archive's name and size."""
    image = components_image(path, platform, text)
    if image["version"] != text:
        fail(f"the {platform} manifest lists the image {image['version']!r}, not {text!r}")
    prefix = f"{releases.rstrip('/')}/download/linux-image-{text}/"
    archive = image["url"][len(prefix):] if image["url"].startswith(prefix) else ""
    if not FILE_NAME.fullmatch(archive):
        fail(f"the {platform} image is at {image['url']!r}, not in the release linux-image-{text}")
    print(archive, image["size"])


COMMANDS = {
    "current": current, "following": following, "set-version": set_version, "older": older,
    "private-file": private_file, "envelope": envelope, "unpack": unpack, "public-der": public_der,
    "signer": signer, "payload": payload, "check-payload": check_payload, "notes": notes,
    "languages": languages, "pointer": pointer, "pointer-facts": pointer_facts, "body": body,
    "pointer-patches": pointer_patches, "patch-name": patch_name, "patch-list": patch_list,
    "patch-tags": patch_tags, "patch-sources": patch_sources,
    "patch-recipe": patch_recipe, "patch-record": patch_record, "patch-fits": patch_fits,
    "file-facts": file_facts, "release-state": release_state, "check-release": check_release,
    "pin": pin, "sums": sums, "digests": file_digests, "raw-sha512": raw_sha512,
    "components": components, "check-components": check_components,
    "pinned-components": pinned_components,
}


def main(arguments):
    prog = os.environ.get("CM_RELEASE_PROG", "release")
    if not arguments or arguments[0] not in COMMANDS:
        print(f"{prog}: unknown helper command {arguments[:1]}", file=sys.stderr)
        return 2
    try:
        COMMANDS[arguments[0]](*arguments[1:])
    except Failure as error:
        print(f"{prog}: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
