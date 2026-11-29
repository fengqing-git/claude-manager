"""Pins the packages a base image lacks: signed Debian indexes, the image's package list and
the Depends/Pre-Depends closure of the requested packages (Recommends are never installed)."""

import hashlib
import json
import lzma
import os
from pathlib import Path
import re
import subprocess
import tempfile
import urllib.error
import urllib.request

import debian

ARCHIVES = {"debian": "https://deb.debian.org/debian", "debian-security": "https://deb.debian.org/debian-security"}
SUITES = (("debian", "trixie"), ("debian", "trixie-updates"), ("debian-security", "trixie-security"))
IMAGES = "https://cloud.debian.org/images/cloud/trixie"
KEYS = "https://ftp-master.debian.org/keys"
# Primary keys allowed to sign the indexes: archive (12, 13), security archive (12, 13), release (13).
TRUSTED_KEYS = {
    "archive-key-12.asc": "B8B80B5B623EAB6AD8775C45B7C5D7D6350947F8",
    "archive-key-13.asc": "04B54C3CDCA79751B16BC6B5225629DF75B188BD",
    "archive-key-12-security.asc": "05AB90340C0C5E797F44A8C8254CF3B5AEC0A8F0",
    "archive-key-13-security.asc": "5E04A1E3223A19A20706E20F9904613D4CCE68C6",
    "release-13.asc": "41587F7DB8C774BCCF131416762F67A0B2C39DE4",
}
INDEX_LIMIT = 64 * 1024 * 1024
USER_AGENT = "claude-manager-dev"


def download(url, limit, attempts=3):
    for attempt in range(attempts):
        request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                if not response.geturl().startswith("https://"):
                    raise ValueError("refusing a non-https redirect for " + url)
                data = response.read(limit + 1)
        except (urllib.error.URLError, OSError):
            if attempt + 1 == attempts:
                raise
            continue
        if len(data) > limit:
            raise ValueError("download exceeds its limit: " + url)
        return data


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def keyring(directory):
    """Debian's signing keys, accepted only with the expected primary fingerprints."""
    armored = b""
    for name, fingerprint in TRUSTED_KEYS.items():
        data = download(KEYS + "/" + name, 1024 * 1024)
        shown = subprocess.run(
            ["gpg", "--homedir", str(directory), "--show-keys", "--with-colons"],
            input=data, capture_output=True, check=True, timeout=60,
        ).stdout.decode()
        primary = [line.split(":")[9] for line in shown.splitlines() if line.startswith("fpr:")][:1]
        if primary != [fingerprint]:
            raise ValueError("unexpected Debian key in " + name)
        armored += data
    dearmored = subprocess.run(
        ["gpg", "--homedir", str(directory), "--dearmor"],
        input=armored, capture_output=True, check=True, timeout=60,
    ).stdout
    path = Path(directory) / "debian-archive.gpg"
    path.write_bytes(dearmored)
    return path


def verified_release(archive, suite, keys):
    data = download("{}/dists/{}/InRelease".format(ARCHIVES[archive], suite), 4 * 1024 * 1024)
    status = subprocess.run(
        ["gpgv", "--keyring", str(keys), "--status-fd", "1", "-"],
        input=data, capture_output=True, timeout=60,
    )
    signers = sorted({
        line.split()[-1] for line in status.stdout.decode().splitlines() if line.startswith("[GNUPG:] VALIDSIG ")
    })
    if status.returncode != 0 or not signers or not set(signers) <= set(TRUSTED_KEYS.values()):
        raise ValueError("InRelease of {} is not signed by Debian".format(suite))
    return data, signers


def packages_index(archive, suite, release, arch):
    """`main/binary-<arch>/Packages.xz`, fetched by its signed hash."""
    text = release.decode("utf-8")
    hashes = text.split("\nSHA256:\n", 1)[1].split("\n-----BEGIN PGP SIGNATURE", 1)[0]
    wanted = "main/binary-{}/Packages.xz".format(arch)
    found = [line.split()[0] for line in hashes.splitlines()
             if line.startswith(" ") and line.split()[-1] == wanted]
    if len(found) != 1 or not re.fullmatch(r"[0-9a-f]{64}", found[0]):
        raise ValueError("no signed {} in {}".format(wanted, suite))
    url = "{}/dists/{}/main/binary-{}/by-hash/SHA256/{}".format(ARCHIVES[archive], suite, arch, found[0])
    compressed = download(url, INDEX_LIMIT)
    if sha256(compressed) != found[0]:
        raise ValueError("index hash differs: " + url)
    return found[0], lzma.decompress(compressed, memlimit=8 * INDEX_LIMIT).decode("utf-8")


def image_packages(arch, image):
    """The image's own package list, checked against the image folder's SHA512SUMS."""
    base = "{}/{}/".format(IMAGES, image)
    name = "debian-13-genericcloud-{}-{}.json".format(arch, image)
    sums = download(base + "SHA512SUMS", 1024 * 1024).decode()
    expected = [line.split()[0] for line in sums.splitlines() if line.split()[-1:] == [name]]
    manifest = download(base + name, 4 * 1024 * 1024)
    if len(expected) != 1 or hashlib.sha512(manifest).hexdigest() != expected[0]:
        raise ValueError("image manifest hash differs: " + name)
    document = json.loads(manifest)
    installed = {}
    for entry in document["items"][0]["data"]["packages"]:
        installed[entry["name"].split(":")[0]] = entry["version"]
    return hashlib.sha512(manifest).hexdigest(), installed


class Archive:
    """Every version the suites offer, by package and by what it provides."""

    def __init__(self, arch):
        self.arch = arch
        self.versions = {}

    def add(self, archive, suite, text):
        for fields in debian.stanzas(text):
            if fields.get("Architecture") not in (self.arch, "all"):
                continue
            fields["_archive"] = archive
            fields["_suite"] = suite
            self.versions.setdefault(fields["Package"], []).append(fields)

    def candidate(self, name):
        """The newest version any suite has, as `apt-get install` would pick."""
        found = self.versions.get(name, [])
        best = None
        for fields in found:
            if best is None or debian.compare_versions(fields["Version"], best["Version"]) > 0:
                best = fields
        return best

    def exact(self, name, version):
        for fields in self.versions.get(name, []):
            if fields["Version"] == version:
                return fields
        return None

    def providers(self, name):
        for package, entries in self.versions.items():
            for fields in entries:
                for group in debian.relations(fields.get("Provides", "")):
                    if group[0][0] == name:
                        yield package
                        break


def closure(archive, installed, requested):
    """What to install so `requested` and everything they depend on is satisfied."""
    chosen = {}
    provided = {}
    for package, version in installed.items():
        fields = archive.exact(package, version) or archive.candidate(package)
        for group in debian.relations((fields or {}).get("Provides", "")):
            provided.setdefault(group[0][0], []).append((group[0][2], package))

    def is_met(name, relation, version):
        selected = chosen.get(name)
        current = selected["Version"] if selected else installed.get(name)
        if current is not None and debian.satisfies(current, relation, version):
            return True
        offered = list(provided.get(name, []))
        for fields in chosen.values():
            for group in debian.relations(fields.get("Provides", "")):
                if group[0][0] == name:
                    offered.append((group[0][2], fields["Package"]))
        # An unversioned Provides satisfies only unversioned dependencies (Debian policy 7.5).
        return any(relation is None or (given is not None and debian.satisfies(given, relation, version))
                   for given, _ in offered)

    def choose(name):
        fields = archive.candidate(name)
        if fields is None:
            raise ValueError("no Debian package named " + name)
        chosen[name] = fields
        for field in ("Pre-Depends", "Depends"):
            for group in debian.relations(fields.get(field, "")):
                require(group)

    def require(group):
        if any(is_met(*alternative) for alternative in group):
            return
        for name, relation, version in group:
            candidate = archive.candidate(name)
            if candidate and debian.satisfies(candidate["Version"], relation, version):
                choose(name)
                return
            if relation is None:
                for provider in archive.providers(name):
                    choose(provider)
                    return
        raise ValueError("cannot satisfy " + " | ".join(alternative[0] for alternative in group))

    for name in requested:
        if name not in installed:
            choose(name)
    upgrades = sorted(name for name in chosen if name in installed)
    return [chosen[name] for name in sorted(chosen)], upgrades


def pin(arch, image, requested):
    with tempfile.TemporaryDirectory(prefix="cm-debian-keys-") as home:
        os.chmod(home, 0o700)
        keys = keyring(home)
        archive = Archive(arch)
        indexes = []
        for archive_name, suite in SUITES:
            release, signers = verified_release(archive_name, suite, keys)
            index_sha256, text = packages_index(archive_name, suite, release, arch)
            archive.add(archive_name, suite, text)
            date = [line[6:] for line in release.decode().splitlines() if line.startswith("Date: ")][:1]
            indexes.append({
                "archive": archive_name, "suite": suite, "date": date[0] if date else None,
                "inrelease_sha256": sha256(release), "packages_index_sha256": index_sha256,
                "signing_keys": signers,
            })
    manifest_sha512, installed = image_packages(arch, image)
    selected, upgrades = closure(archive, installed, requested)
    packages = []
    for fields in selected:
        file_name = debian.pool_file_name(fields["Package"], fields["Version"], fields["Architecture"])
        if Path(fields["Filename"]).name != file_name or not debian.FILE_NAME.fullmatch(file_name):
            raise ValueError("unexpected pool file name: " + fields["Filename"])
        packages.append({
            "package": fields["Package"],
            "version": fields["Version"],
            "architecture": fields["Architecture"],
            "file": file_name,
            "url": "{}/{}".format(ARCHIVES[fields["_archive"]], fields["Filename"]),
            "suite": fields["_suite"],
            "size": int(fields["Size"]),
            "sha256": fields["SHA256"],
        })
    return {
        "version": 1,
        "release": "trixie",
        "arch": arch,
        "requested": list(requested),
        "image": {"name": "debian-13-genericcloud-" + arch, "version": image, "manifest_sha512": manifest_sha512},
        "indexes": indexes,
        "index_signature_verified": True,
        "upgrades_installed": upgrades,
        "packages": packages,
    }
