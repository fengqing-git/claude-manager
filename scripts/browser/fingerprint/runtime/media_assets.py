"""Private bounded media sidecar; the existing inline config limit stays unchanged."""

import hashlib
import json
import os
from pathlib import Path
import stat
import re

from .compact import compact_script
from .config import private_directory

MEDIA_FILE = "fingerprint-media-sample.js"
MEDIA_SOURCE_LIMIT = 32768
MEDIA_EVIDENCE_LIMIT = 4 * 1024 * 1024
MEDIA_CONTEXTS = {"virtualMediaMain": "main", "virtualMediaIframe": "iframe", "virtualMediaOop": "oopif"}
LEGACY_CONTEXT_LIMIT = 64
MEDIA_CONTEXT_LIMIT = LEGACY_CONTEXT_LIMIT + 3 * (3 * 2 + 1)
PREFIX = "async function mediaSample(options = {}) {"


def selected(manifest):
    if not isinstance(manifest, dict):
        raise ValueError("A media runner manifest is required")
    enabled = manifest.get("virtual_media", False)
    if type(enabled) is not bool:
        raise ValueError("Virtual media opt-in must be a boolean")
    version = manifest.get("media_profile_version")
    if enabled:
        if (type(version) is not int or version != 1 or not isinstance(manifest.get("modes"), dict)
                or manifest["modes"].get("media") is not True):
            raise ValueError("Virtual media v1 requires explicit media opt-in")
    elif (version is not None or manifest.get("media_source_sha256") is not None
          or type(manifest.get("media_source_bytes", 0)) is not int or manifest.get("media_source_bytes", 0) != 0):
        raise ValueError("An unrequested media profile cannot carry a source claim")
    return enabled


def context_limit(manifest):
    return MEDIA_CONTEXT_LIMIT if isinstance(manifest, dict) and selected(manifest) else LEGACY_CONTEXT_LIMIT


def sample_source():
    path = Path(__file__).resolve().parents[1] / "media/renderer/probe.js"
    data = path.read_bytes()
    if not 0 < len(data) <= MEDIA_SOURCE_LIMIT:
        raise ValueError("Owned virtual media probe exceeds its source bound")
    body = compact_script(data.decode("utf-8"))
    source = PREFIX + "\nconst probe=" + body.rstrip(";\n") + ";\n" + """
if(options.fakeMediaAttested!==true)throw Error('Native fake media attestation required');
const value=await probe(options);
const documentPolicy=document.permissionsPolicy||document.featurePolicy;
const permissions={};
for(const name of ['camera','microphone'])permissions[name]=(await navigator.permissions.query({name})).state;
return {kind:'cm-virtual-media-observation-v1',realm:{globalType:globalThis.constructor.name,
document:typeof document==='object',origin:globalThis.origin,locationOrigin:location.origin,
secure:isSecureContext,embedded:window!==window.top,active:navigator.userActivation.hasBeenActive,
visible:document.visibilityState==='visible',permissions,
policy:{camera:documentPolicy?.allowsFeature('camera')===true,
microphone:documentPolicy?.allowsFeature('microphone')===true},
policySource:document.permissionsPolicy?'permissionsPolicy':document.featurePolicy?'featurePolicy':'unavailable'},value};
}
"""
    if "\0" in source or len(source.encode()) > MEDIA_SOURCE_LIMIT:
        raise ValueError("Standalone virtual media source exceeded its unchanged bound")
    return source


def write_media_asset(output, modes, enabled):
    output = private_directory(output)
    if type(enabled) is not bool or enabled and modes.get("media") is not True:
        raise ValueError("--virtual-media requires explicit --media")
    if not enabled:
        return {"virtual_media": False, "media_profile_version": None,
                "media_source_sha256": None, "media_source_bytes": 0}
    data = sample_source().encode("utf-8")
    descriptor = os.open(output / MEDIA_FILE, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "wb") as stream:
        os.fchmod(stream.fileno(), 0o600)
        stream.write(data)
    return {"virtual_media": True, "media_profile_version": 1,
            "media_source_sha256": hashlib.sha256(data).hexdigest(), "media_source_bytes": len(data)}


def read_media_asset(output, manifest):
    output = private_directory(output)
    enabled = selected(manifest)
    try:
        descriptor = os.open(output / MEDIA_FILE, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    except FileNotFoundError:
        if enabled:
            raise ValueError("Selected virtual media sample is missing") from None
        return None
    with os.fdopen(descriptor, "rb") as stream:
        before = os.fstat(stream.fileno())
        if not enabled or not (stat.S_ISREG(before.st_mode) and before.st_nlink == 1
                and stat.S_IMODE(before.st_mode) == 0o600 and before.st_uid == os.geteuid()
                and 0 < before.st_size <= MEDIA_SOURCE_LIMIT):
            raise ValueError("A selected private owned bounded regular media source is required")
        data = stream.read(MEDIA_SOURCE_LIMIT + 1)
        after = os.fstat(stream.fileno())
    stamp = lambda item: (item.st_dev, item.st_ino, item.st_size, item.st_mode, item.st_uid,
                         item.st_nlink, item.st_mtime_ns, item.st_ctime_ns)
    if (stamp(before) != stamp(after) or len(data) != before.st_size
            or hashlib.sha256(data).hexdigest() != manifest.get("media_source_sha256")
            or type(manifest.get("media_source_bytes")) is not int or len(data) != manifest["media_source_bytes"]):
        raise ValueError("Private media sample changed or differs from its manifest")
    text = data.decode("utf-8")
    if not text.startswith(PREFIX) or "\0" in text:
        raise ValueError("A bounded standalone media function is required")
    return text


def save_observation(output, name, value):
    output = private_directory(output)
    if not re.fullmatch(r"fingerprint-context-[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}-[123]-virtualMedia(?:Main|Iframe|Oop)\.json", name):
        raise ValueError("A canonical private media evidence filename is required")
    data = json.dumps(value, ensure_ascii=False, separators=(",", ":"), allow_nan=False).encode()
    if not 0 < len(data) <= MEDIA_EVIDENCE_LIMIT:
        raise ValueError("Actual media evidence exceeded its dedicated byte bound")
    descriptor = os.open(output / name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    with os.fdopen(descriptor, "wb") as stream:
        os.fchmod(stream.fileno(), 0o600)
        stream.write(data)
