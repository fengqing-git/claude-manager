"""Extend existing acceptance evidence without weakening any original checks."""

from __future__ import annotations

from .probes import validate_modes
from .screen import account_identity_sample, native_screen_changes
from .proofs import (validate_attestation, validate_captured_proof, validate_font_proof, validate_oop_proof,
                     validate_permissions, validate_service_proof)
from .validation import (bounded_json, compare_rounds, digest,
                         ensure, validate_active_document, validate_extended, validate_sample)
from .readback_evidence import summary as readback_summary
from .media_assets import MEDIA_CONTEXTS, read_media_asset, save_observation, selected
from .media_validation import bounded as bounded_media, validate as validate_media
from .media_summary import summary as media_summary
from .transfer_assets import (CONTEXTS as TRANSFER_CONTEXTS, context_limit, read_asset as read_transfer_asset,
                              save_observation as save_transfer_observation, selected as transfer_selected)
from .transfer_observation import bounded as bounded_transfer, validate as validate_transfer, summary as transfer_summary

CONTEXTS = {"serviceWorker": "service", "oopIframe": "oopif", "document": "main"}
OPTIONAL_CONTEXTS = {"capturedDocument": "main"}
PROOFS = {"attestation", "permissions", "serviceWorkerProof", "oopProof", "fontProof", "capturedProof"}


class RuntimeEvidence:
    def __init__(self, legacy, modes):
        validate_modes(modes)
        self.legacy, self.modes = legacy, dict(modes)
        self.rounds, self.coverage, self.extra, self.proofs = {}, {}, {}, {}
        self.media_samples = {}
        self.transfer_samples = {}
        self.manifest = None
        self.events = 0
        self.finished = False

    def __getattr__(self, name):
        return getattr(self.legacy, name)

    def probe(self, request):
        from native_acceptance_evidence import account_id, phase_id

        account, phase = account_id(request["account"]), phase_id(request["phase"])
        key = (account, phase)
        ensure(key not in self.rounds, "An extended account phase cannot be replaced")
        envelope = request.get("probe")
        self.save(f"fingerprint-raw-{account}-{phase}.json", envelope)
        ensure(isinstance(envelope, dict) and set(envelope) == {"legacy", "extended"},
               "The original and extended probes must both be present")
        if isinstance(self.manifest, dict) and self.manifest.get("readback_profile_version") == 2:
            for observation in envelope.get("extended", {}).get("realms", {}).values():
                if observation.get("status") == "executed":
                    ensure("readback" in observation.get("value", {}),
                           "Version 2 cannot accept historical samples without native readback evidence")
        legacy = self.legacy.probe({**request, "probe": envelope["legacy"]})
        normalized, coverage = validate_extended(envelope["extended"], self.modes)
        self.rounds[key], self.coverage[key] = normalized, coverage
        first = self.rounds.get((account, 1))
        stable = phase == 1 or first is not None and normalized.keys() == first.keys() and all(
            account_identity_sample(sample) == account_identity_sample(first[context])
            for context, sample in normalized.items())
        analysis = {"account": account, "phase": phase, "normalized": normalized,
                    "normalized_sha256": digest(normalized), "coverage": coverage,
                    "stable_from_first_start": stable,
                    "stability_scope": "account_identity_excluding_native_screen_environment",
                    "raw_stable_from_first_start": phase == 1 or normalized == first,
                    "native_screen_changes": {context: native_screen_changes(first.get(context, {}), sample)
                        for context, sample in normalized.items()} if first is not None else {},
                    "full_fingerprint_acceptance_passed": False}
        self.save(f"fingerprint-analysis-{account}-{phase}.json", analysis)
        ensure(stable, "Extended fingerprint changed after reopening the same account")
        return {**legacy, "extended": {key: analysis[key] for key in (
            "normalized_sha256", "coverage", "stable_from_first_start", "full_fingerprint_acceptance_passed")}}

    def context(self, request):
        from native_acceptance_evidence import account_id, phase_id

        ensure(isinstance(request, dict) and set(request) == {"v", "op", "account", "phase", "context", "value"},
               "An exact dedicated extended context request is required")
        account, phase = account_id(request["account"]), phase_id(request["phase"])
        context, value = request["context"], request["value"]
        ensure(context in {*CONTEXTS, *OPTIONAL_CONTEXTS, *PROOFS, *MEDIA_CONTEXTS, *TRANSFER_CONTEXTS},
               "Unknown extended fingerprint context")
        if context not in MEDIA_CONTEXTS:
            (bounded_transfer if context in TRANSFER_CONTEXTS else bounded_json)(value)
        key = (account, phase, context)
        ensure(key not in self.extra and key not in self.proofs and key not in self.media_samples and key not in self.transfer_samples
               and self.events < context_limit(self.manifest),
               "An extended context cannot be replayed or exceed its bound")
        self.events += 1
        ensure((account, phase) in self.rounds, "A native account round must precede extra contexts")
        ensure(isinstance(self.manifest, dict), "The private runner manifest is required for native hooks")
        if context in TRANSFER_CONTEXTS:
            ensure(transfer_selected(self.manifest), "Canvas transfer requires its explicitly selected profile")
            name = f"fingerprint-context-{account}-{phase}-{context}.json"
            custom_save = getattr(self.legacy, "save_transfer", None)
            if custom_save is None:
                save_transfer_observation(self.legacy.root, name, value)
            else:
                custom_save(name, value)
            read_transfer_asset(self.legacy.root, self.manifest)
            proofs = {name: row for (owner, start, name), row in self.proofs.items() if owner == account and start == phase}
            ensure("attestation" in proofs and "permissions" in proofs,
                   "Native diagnostic and permission evidence must precede Canvas transfer")
            if context == "canvasTransferOop":
                ensure("oopProof" in proofs, "Canvas transfer needs its actual native OOP frame proof")
            checked = validate_transfer(value, TRANSFER_CONTEXTS[context], self.manifest, proofs)
            self.save(f"fingerprint-transfer-validation-{account}-{phase}-{context}.json", checked)
            self.transfer_samples[key] = checked
            return {"saved": True, "verified": True, "canvasTransferPassed": checked["ready"],
                    "coverage": checked["coverage"], "coverageGaps": checked["gaps"]}
        if context in MEDIA_CONTEXTS:
            ensure(selected(self.manifest), "Virtual media requires its explicitly selected versioned manifest")
            custom_save = getattr(self.legacy, "save_media", None)
            if custom_save is None:
                save_observation(self.legacy.root, f"fingerprint-context-{account}-{phase}-{context}.json", value)
            else:
                custom_save(f"fingerprint-context-{account}-{phase}-{context}.json", value)
            bounded_media(value)
            read_media_asset(self.legacy.root, self.manifest)
            proof = {name: row for (owner, start, name), row in self.proofs.items() if owner == account and start == phase}
            ensure("attestation" in proof and "permissions" in proof,
                   "Native fake-device and permission evidence must precede virtual media")
            if context == "virtualMediaOop":
                ensure("oopProof" in proof, "Virtual media needs the actual OOP frame proof")
            checked = validate_media(value, MEDIA_CONTEXTS[context], self.manifest, proof)
            self.media_samples[key] = checked
            return {"saved": True, "verified": True, "virtualMediaPassed": checked["ready"],
                    "coverage": checked["coverage"], "coverageGaps": checked["gaps"]}
        if context in PROOFS:
            if context == "attestation":
                validate_attestation(value, self.manifest, self.legacy.root, account)
            else:
                ensure((account, phase, "attestation") in self.proofs, "Native attestation must precede active operations")
                if context == "permissions":
                    validate_permissions(value, self.modes)
                elif context == "serviceWorkerProof":
                    validate_service_proof(value, self.manifest)
                elif context == "oopProof":
                    validate_oop_proof(value, self.manifest)
                elif context == "capturedProof":
                    validate_captured_proof(value, self.manifest, self.legacy.root, account, self.modes)
                    ensure(value["attestation"]["browserIdentity"] == self.proofs[(account, phase, "attestation")]["browserIdentity"],
                           "Captured repeat must use the same attested native browser process")
                else:
                    validate_font_proof(value, self.manifest)
            self.proofs[key] = value
            self.save(f"fingerprint-context-{account}-{phase}-{context}.json", value)
            return {"saved": True, "verified": True}
        self.save(f"fingerprint-context-{account}-{phase}-{context}.json", value)
        ensure((account, phase, "attestation") in self.proofs and (account, phase, "permissions") in self.proofs,
               "Native fake-device and permission evidence must precede active samples")
        if context in {"serviceWorker", "oopIframe"}:
            proof = "serviceWorkerProof" if context == "serviceWorker" else "oopProof"
            ensure((account, phase, proof) in self.proofs, "The actual native execution context proof is missing")
        if context == "capturedDocument":
            ensure((account, phase, "capturedProof") in self.proofs, "Fresh native capture and permission proof is required")
        if self.manifest.get("readback_profile_version") == 2:
            ensure("readback" in value, "Version 2 context lacks native readback evidence")
        normalized, api = validate_sample(value, {**CONTEXTS, **OPTIONAL_CONTEXTS}[context], self.modes, fake_attested=True)
        active = validate_active_document(value, self.modes, self.manifest) if context in {"document", "capturedDocument"} else {}
        if context == "capturedDocument":
            original = self.extra.get((account, phase, "document"))
            ensure(original is not None and account_identity_sample(original["normalized"])
                   == account_identity_sample(normalized),
                   "The captured document changed from its same-phase uncaptured sample")
        self.extra[key] = {"normalized": normalized, "api": api, "active": active}
        if context == "capturedDocument":
            self.extra[key]["captured_native_screen_changes"] = native_screen_changes(original["normalized"], normalized)
        return {"saved": True, "api": api, "normalized_sha256": digest(normalized),
                "oop_process_verified": True if context == "oopIframe" else None}

    def summary(self):
        coverage = {f"{account}/{phase}": value for (account, phase), value in self.coverage.items()}
        additional = {}
        for (account, phase, context), observation in self.extra.items():
            first = self.extra.get((account, 1, context))
            additional[f"{account}/{phase}/{context}"] = {
                "api": observation["api"], "normalized_sha256": digest(observation["normalized"]),
                "stable_from_first_start": phase == 1 or first is not None
                and account_identity_sample(first["normalized"]) == account_identity_sample(observation["normalized"]),
                "raw_stable_from_first_start": phase == 1 or first is not None
                and first["normalized"] == observation["normalized"],
                "native_screen_changes": native_screen_changes(first["normalized"], observation["normalized"])
                if first is not None else {},
                "captured_native_screen_changes": observation.get("captured_native_screen_changes"),
                "active": observation["active"],
                "oop_process_verified": (account, phase, "oopProof") in self.proofs if context == "oopIframe" else None}
        result = {"version": 1, "modes": self.modes, "completed_account_starts": len(self.rounds),
                  "coverage": coverage, "additional_contexts": additional, "baseline_passed": False,
                  "all_realms_verified": False, "full_fingerprint_acceptance_passed": False,
                  "execution_completed": False,
                  "capture_scope": {"initial_baseline_and_full_contexts": "outside_capture_gate",
                      "repeated_main_documents": [f"{account}/{phase}" for account, phase, context in self.extra
                          if context == "capturedDocument"],
                      "service_worker_or_oop_repeated_under_capture": False, "OS_service_attribution_verified": False},
                  "normalization": {"raw_preserved": True, "ignored_execution_fields": [
                      "realm", "rendering.context", "rendering.speech.speak", "rendering.speech.speakExecuted",
                      "rendering.media.captures", "rendering.media.captureExecuted"],
                      "collection_order_sorted": ["speech.voices", "media.devices", "fontPolicy.localFonts.names"],
                      "document_scoped_media_group_ids": "compare device membership; retain raw salts and require within-document stability"},
                  "missing_verification": ["service_worker_source_activation_hook", "oop_iframe_process_attestation",
                      "local_font_permission_and_blob", "same_origin_owned_remote_font", "native_fake_media_attestation_capture",
                      "native_screen_resize_fullscreen_input", "OS_service_font_or_speech_network_containment"]}
        try:
            result.update(compare_rounds(self.rounds))
        except ValueError as error:
            result["incomplete_reason"] = str(error)
        accounts = sorted({account for account, phase in self.rounds if phase == 1})
        starts = [(account, phase) for account in accounts for phase in (1, 2)]
        complete = len(accounts) == 3 and all((account, phase, context) in self.extra
            for account, phase in starts for context in CONTEXTS)
        if complete:
            stable = all(account_identity_sample(self.extra[(account, 1, context)]["normalized"])
                         == account_identity_sample(self.extra[(account, 2, context)]["normalized"])
                         for account in accounts for context in CONTEXTS)
            unique = all(len({digest(account_identity_sample(self.extra[(account, 1, context)]["normalized"]))
                              for account in accounts}) == 3
                         for context in CONTEXTS)
            result["additional_contexts_stability_scope"] = "account_identity_excluding_native_screen_environment"
            result["additional_contexts_raw_stable"] = all(
                self.extra[(account, 1, context)]["normalized"] == self.extra[(account, 2, context)]["normalized"]
                for account in accounts for context in CONTEXTS)
            result["additional_contexts_stable"] = stable
            result["additional_contexts_unique"] = unique
            result["all_realms_verified"] = stable and unique
            if stable and unique:
                result["missing_verification"] = result["missing_verification"][2:]
        active = {name: complete and all(self.extra[(account, phase, "document")]["active"][name]
                  for account, phase in starts) for name in ("localFonts", "remoteFont", "mediaCapture", "speech")}
        active["remoteFont"] &= all((account, phase, "fontProof") in self.proofs for account, phase in starts)
        result["active_verification"] = active
        for name, missing in (("localFonts", "local_font_permission_and_blob"),
                              ("remoteFont", "same_origin_owned_remote_font"),
                              ("mediaCapture", "native_fake_media_attestation_capture")):
            if active[name] and missing in result["missing_verification"]:
                result["missing_verification"].remove(missing)
        domains = {}
        if complete:
            for context in CONTEXTS:
                samples = [self.extra[(account, 1, context)]["normalized"] for account in accounts]
                for api in ("webgl", "webgl2"):
                    supported = [sample["device"][api]["supported"] for sample in samples]
                    domains[context + "." + api] = (len({sample["device"][api]["pixels"] for sample in samples}) == 3
                        if all(supported) else None if not any(supported) else False)
            documents = [self.extra[(account, 1, "document")]["normalized"]["rendering"] for account in accounts]
            if active["localFonts"]:
                domains["localFontSet"] = len({digest(sample["fontPolicy"]["localFonts"]["names"]) for sample in documents}) == 3
            if active["speech"]:
                domains["speechAliases"] = len({sample["speech"]["hash"] for sample in documents}) == 3
            if active["mediaCapture"]:
                for kind in ("audioinput", "videoinput"):
                    ids = [sorted(device["id"] for device in sample["media"]["devices"]
                        if device["kind"] == kind and device["id"] not in {"", "default", "communications"}) for sample in documents]
                    domains[kind + "Ids"] = all(ids) and len({digest(value) for value in ids}) == 3
                domains["mediaAliases"] = len({sample["media"]["hash"] for sample in documents}) == 3
        result["distinct_identity_domains"] = domains
        result["api_fingerprint_acceptance_passed"] = (result["baseline_passed"] and result["all_realms_verified"]
            and all(active.values()) and all(value is not False for value in domains.values()))
        result["native_readback_acceptance"] = readback_summary(self)
        if result["native_readback_acceptance"]["required_by_manifest"]:
            result["api_fingerprint_acceptance_passed"] &= result["native_readback_acceptance"]["passed"]
        result["agreed_scope_acceptance_passed"] = False
        result["agreed_scope_missing_verification"] = ["virtual_media_actual_capture_profile",
            "Canvas_object_and_frame_transfer_paths", "native_display_and_input_regression", "production_core_regression"]
        result["deferred_by_user"] = ["OS_service_font_or_speech_network_containment"]
        result["virtual_media_acceptance"] = media_summary(self)
        result["virtual_media_acceptance_passed"] = result["virtual_media_acceptance"]["passed"]
        if result["virtual_media_acceptance_passed"]:
            result["agreed_scope_missing_verification"].remove("virtual_media_actual_capture_profile")
        result["canvas_transfer_acceptance"] = transfer_summary(self)
        if result["canvas_transfer_acceptance"]["required_by_manifest"]:
            result["api_fingerprint_acceptance_passed"] &= result["canvas_transfer_acceptance"]["passed"]
        if result["canvas_transfer_acceptance"]["passed"]:
            result["agreed_scope_missing_verification"].remove("Canvas_object_and_frame_transfer_paths")
        return result

    def final(self):
        original = self.legacy.final()
        result = self.summary()
        result["execution_completed"] = True
        self.save("fingerprint-summary.json", result)
        self.finished = True
        ensure(result["baseline_passed"], "Extended three-account restart or uniqueness checks failed")
        ensure(result["all_realms_verified"], "The native ServiceWorker, OOP, or active document hooks did not complete")
        ensure(all(value is not False for value in result["distinct_identity_domains"].values()),
               "A tested account-specific fingerprint domain was shared across accounts")
        if result["native_readback_acceptance"]["required_by_manifest"]:
            ensure(result["native_readback_acceptance"]["passed"],
                   "Actual version 2 readback coverage, restart stability or per-domain isolation failed")
        if result["virtual_media_acceptance"]["required_by_manifest"]:
            ensure(result["virtual_media_acceptance_passed"],
                   "Actual virtual media capture, constraints, identity stability or per-domain isolation failed")
        if result["canvas_transfer_acceptance"]["required_by_manifest"]:
            ensure(result["canvas_transfer_acceptance"]["passed"],
                   "Actual Canvas object/frame transfer, alpha/crop/color, stability or isolation failed")
        return {**original, "fingerprint_extended": result}

    def incomplete(self):
        if not self.finished:
            self.save("fingerprint-summary-incomplete.json", self.summary())


def fixture_type(base):
    class RuntimeFixture(base):
        def __init__(self, output, modes):
            super().__init__(output)
            self.fingerprint_modes = modes

        def start(self):
            super().start()
            self.evidence = RuntimeEvidence(self.evidence, self.fingerprint_modes)
            return self

        def dispatch(self, request):
            if isinstance(request, dict) and request.get("op") == "fingerprint_context":
                ensure(type(request.get("v")) is int and request["v"] == 1,
                       "Versioned private fingerprint context required")
                ensure(request.get("account") in self.account_proxies, "Only an assigned dedicated test account is allowed")
                return self.evidence.context(request)
            return super().dispatch(request)

        def close(self):
            evidence = getattr(self, "evidence", None)
            try:
                if isinstance(evidence, RuntimeEvidence):
                    evidence.incomplete()
            finally:
                super().close()

    return RuntimeFixture
