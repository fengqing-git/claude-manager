"""Compare virtual identities independently of shared capabilities and live signal pixels."""

from .media_assets import MEDIA_CONTEXTS, selected
from .media_validation import digest


def summary(evidence):
    manifest = evidence.manifest
    required = isinstance(manifest, dict) and selected(manifest)
    rows = evidence.media_samples
    accounts = sorted({account for account, phase in evidence.rounds if phase == 1})
    contexts = tuple(MEDIA_CONTEXTS)
    starts = [(account, phase) for account in accounts for phase in (1, 2)]
    starts.extend(sorted(key for key in evidence.rounds if key[1] > 2))
    expected = [(account, phase, context) for account, phase in starts for context in contexts]
    missing = [list(key) for key in expected if key not in rows]
    complete = required and len(accounts) == 3 and not missing
    result = {"required_by_manifest": required, "profile_version": 1 if required else None,
              "expected_starts": len(starts), "primary_media_contexts": 18,
              "expected_media_contexts": len(expected), "observed_media_contexts": len(rows),
              "missing": missing, "passed": False,
              "status": "not_verified" if required else "not_requested",
              "coverage": {"/".join(map(str, key)): value["coverage"] for key, value in rows.items()},
              "coverage_gaps": {"/".join(map(str, key)): value["gaps"] for key, value in rows.items() if value["gaps"]},
              "standard_common": ["fixed public capabilities/settings", "video/photo dimensions and SDR color",
                                  "48000 Hz mono PCM and capture block size", "live camera/audio signal content"],
              "not_tested": ["AEC effectiveness without an echo reference", "real hardware drivers and physical unplug"],
              "normalization": "per-document group salts and changing live pixels/PCM are retained but excluded from identity"}
    if not complete:
        return result
    expected_domains = {kind + suffix for kind in ("audioinput", "videoinput", "audiooutput") for suffix in (".id", ".alias")}
    ready = all(row["ready"] and set(row["identities"]) == expected_domains for row in rows.values())
    if not ready:
        result["ready"] = False
        return result
    stable = {"/".join(map(str, key)): row["identities"] == rows[(key[0], 1, key[2])]["identities"]
              for key, row in rows.items() if (key[0], 1, key[2]) in rows}
    unique = {context + "." + domain: len({rows[(account, 1, context)]["identities"][domain] for account in accounts}) == 3
              for context in contexts for domain in expected_domains}
    same_origin = {f"{account}/{phase}": rows[(account, phase, "virtualMediaMain")]["identities"]
                   == rows[(account, phase, "virtualMediaIframe")]["identities"]
                   for account in accounts for phase in (1, 2)}
    partitioned = {f"{account}/{phase}": all(rows[(account, phase, "virtualMediaMain")]["identities"][kind + ".id"]
                   != rows[(account, phase, "virtualMediaOop")]["identities"][kind + ".id"]
                   for kind in ("audioinput", "videoinput", "audiooutput"))
                   for account in accounts for phase in (1, 2)}
    canonical = len({digest(row["canonical"]) for row in rows.values()}) == 1
    passed = ready and all(stable.values()) and all(unique.values()) and all(same_origin.values()) and all(partitioned.values()) and canonical
    result.update(status="executed" if passed else "not_verified", passed=passed,
                  ready=ready, stable_identity=stable, unique_identity_domains=unique,
                  same_origin_consistent=same_origin, origin_partitioned=partitioned,
                  shared_capabilities_consistent=canonical)
    return result
