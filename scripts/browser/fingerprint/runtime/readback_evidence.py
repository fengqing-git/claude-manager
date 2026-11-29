"""Require each protected native readback domain across actual account realms."""

from .validation import BASELINE_REALMS, digest


def compare_domains(observations, accounts, contexts):
    required = {(account, phase, context) for account in accounts
                for phase in (1, 2) for context in contexts}
    missing = sorted(required - observations.keys())
    result = {"passed": False, "required_observations": len(required),
              "observed_required": len(required & observations.keys()),
              "missing": [list(key) for key in missing], "coverage_incomplete": [],
              "unique_domains": {}, "stable_domains": {}, "consistent_realms": {}}
    if len(accounts) != 3 or missing:
        return result
    result["coverage_incomplete"] = [list(key) for key, value in observations.items()
                                     if not value["ready"]]
    for context in contexts:
        rows = [observations[(account, 1, context)]["identities"] for account in accounts]
        domains = set(rows[0])
        same_shape = bool(domains) and all(set(row) == domains for row in rows)
        result["unique_domains"][context + ".shape"] = same_shape
        if not same_shape:
            continue
        for domain in sorted(domains):
            result["unique_domains"][context + "." + domain] = len({row[domain] for row in rows}) == 3
    for account in accounts:
        first = {context: observations[(account, 1, context)]["identities"] for context in contexts}
        for (member, phase, context), value in observations.items():
            if member != account or context not in first:
                continue
            result["stable_domains"][f"{account}/{phase}/{context}"] = value["identities"] == first[context]
        shared = {}
        consistent = True
        for row in first.values():
            for domain, value in row.items():
                if domain in shared and shared[domain] != value:
                    consistent = False
                shared[domain] = value
        result["consistent_realms"][account] = consistent
    result["passed"] = (not result["coverage_incomplete"] and
                        all(result["unique_domains"].values()) and
                        all(result["stable_domains"].values()) and
                        all(result["consistent_realms"].values()))
    return result


def observation(sample, coverage):
    readback, validated = sample.get("readback", {}), coverage.get("readback", {})
    ready = set(readback) == {"canvas", "hdrCanvas", "audio"}
    identities = {}
    for name in ("canvas", "hdrCanvas", "audio"):
        item, checked = readback.get(name, {}), validated.get(name, {})
        status = checked.get("status")
        ready &= status == "executed" or name == "audio" and status == "not_exposed_in_worker"
        members = item.get("identities", {})
        ready &= isinstance(members, dict) and (bool(members) or name == "audio"
                                                and status == "not_exposed_in_worker")
        if isinstance(members, dict):
            identities.update({name + "." + key: value for key, value in members.items()})
    gpu = coverage.get("gpu_readback", {})
    ready &= gpu.get("status") == "executed"
    for name in ("webgl", "webgl2", "webgpu"):
        ready &= sample.get("device", {}).get(name, {}).get("supported") is True
    members = gpu.get("identities", {})
    ready &= isinstance(members, dict) and bool(members)
    if isinstance(members, dict):
        identities.update({"gpu." + key: value for key, value in members.items()})
    ready &= bool(identities) and all(isinstance(value, str) and len(value) == 64
                                    and all(c in "0123456789abcdef" for c in value)
                                    for value in identities.values())
    return {"ready": bool(ready), "identities": identities,
            "coverage_sha256": digest({"readback": validated, "gpu": gpu})}


def summary(evidence):
    required = isinstance(evidence.manifest, dict) and evidence.manifest.get("readback_profile_version") == 2
    accounts = sorted({account for account, phase in evidence.rounds if phase == 1})
    contexts = ["baseline." + context for context in BASELINE_REALMS]
    contexts += ["active.document", "active.serviceWorker", "active.oopIframe"]
    observations = {}
    for (account, phase), samples in evidence.rounds.items():
        for context, sample in samples.items():
            coverage = evidence.coverage[(account, phase)][context].get("api", {})
            observations[(account, phase, "baseline." + context)] = observation(sample, coverage)
    for (account, phase, context), value in evidence.extra.items():
        if context in {"document", "serviceWorker", "oopIframe"}:
            observations[(account, phase, "active." + context)] = observation(value["normalized"], value["api"])
    result = compare_domains(observations, accounts, contexts)
    result["required_by_manifest"] = required
    result["profile_version"] = 2
    result["passed"] &= required
    result["standard_common"] = ["browser_version", "native_screen_environment",
        "quantized_audio_bytes", "GPU_coarse_color_formats", "GPU_integer_and_compute_results"]
    result["coverage"] = {"/".join(map(str, key)): {"ready": value["ready"],
        "coverage_sha256": value["coverage_sha256"]} for key, value in observations.items()}
    return result
