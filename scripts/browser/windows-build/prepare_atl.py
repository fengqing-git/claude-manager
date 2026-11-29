"""Fetch exact ATL payloads from the existing public VS2022 catalog, without installation."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import urllib.parse
import urllib.request
import zipfile

from archive_workspace import owned_workspace
from portable_sdk_x86 import archive_members
from prepare_support import checked_path, read_json


def main():
    previous, _, guard = owned_workspace()
    lock = read_json(previous / "atl-lock.json")
    base = checked_path(Path("C:/ProgramData/Microsoft/VisualStudio/Packages/_Instances"))
    matches = []
    for directory in base.iterdir():
        if directory.is_dir():
            checked_path(directory)
            path = directory / "catalog.json"
            if path.is_file() and not path.is_symlink() and path.stat().st_size == lock["catalog_bytes"]:
                data = path.read_bytes()
                if hashlib.sha256(data).hexdigest() == lock["catalog_sha256"]:
                    matches.append(data)
    if len(matches) != 1:
        raise ValueError("The exact public installed VS2022 catalog was not found")
    catalog = json.loads(matches[0])
    selected = {item["id"]: item for item in catalog["packages"] if item.get("id") in {package["id"] for package in lock["packages"]}}
    output = checked_path(previous / "atl-source")
    output.mkdir()
    (output / "catalog-public.json").write_bytes(matches[0])
    report = {"catalog_sha256": lock["catalog_sha256"], "payload_version": lock["payload_version"],
              "toolset_directory_version": lock["toolset_directory_version"], "status": "running",
              "installer_executed": False, "system_vs_changed": False, "packages": [], "space_before": guard()}
    try:
        for package in lock["packages"]:
            item = selected[package["id"]]
            if item.get("version") != lock["payload_version"] or item.get("type") != "Vsix" or len(item.get("payloads", [])) != 1:
                raise ValueError("The official ATL package identity differs")
            payload = item["payloads"][0]
            if payload.get("sha256") != package["sha256"] or payload.get("size") != package["bytes"]:
                raise ValueError("The public catalog and ATL lock differ")
            url = urllib.parse.urlsplit(payload["url"])
            if url.scheme != "https" or url.hostname != "download.visualstudio.microsoft.com" or not url.path.startswith("/download/pr/") or url.query or url.fragment:
                raise ValueError("An exact public Microsoft ATL payload URL is required")
            if payload["fileName"] != package["id"] + ".vsix":
                raise ValueError("The ATL payload name differs")
            archive = output / payload["fileName"]
            with urllib.request.urlopen(payload["url"], timeout=60) as incoming:
                data = incoming.read(package["bytes"] + 1)
            if len(data) != package["bytes"] or hashlib.sha256(data).hexdigest() != package["sha256"]:
                raise ValueError("The official ATL payload size or SHA256 differs")
            with archive.open("xb") as stream:
                stream.write(data)
            with zipfile.ZipFile(archive) as package_zip:
                members = list(archive_members(package_zip))
                files = [{"path": str(path), "bytes": info.file_size} for info, path in members if not info.is_dir()]
            report["packages"].append({**package, "url": payload["url"], "files": files,
                                       "signer_catalog_ref": payload.get("signer")})
            guard()
        report["status"] = "downloaded_and_inspected"
    except BaseException as error:
        report.update({"status": "failed_preserved", "error_type": type(error).__name__})
        raise
    finally:
        try:
            report["space_after"] = guard()
        except (OSError, ValueError) as error:
            report.update({"status": "failed_preserved", "space_error": type(error).__name__})
        (output / "download-receipt.json").write_text(json.dumps(report, indent=2))
    print(json.dumps({"status": report["status"], "packages": [
        {"id": item["id"], "files": len(item["files"]), "examples": item["files"][:8]} for item in report["packages"]]}))


if __name__ == "__main__":
    main()
