"""Checked native media routing sources only; never capture or access account data."""

from functools import lru_cache
from pathlib import Path
import sys
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[4]
sys.path.insert(0, str(ROOT))
from scripts.browser.fingerprint.media.browser import patch
from scripts.browser.fingerprint.media.common import patch as common
from scripts.browser.fingerprint.media.renderer.baseline import recorded_overlay


@lru_cache(maxsize=1)
def pristine_sources():
    import macos_pipeline as integration

    integration.validate()
    originals, _ = recorded_overlay()
    return {path: originals[path] for path in patch.PATHS}


def translated(index):
    path = patch.PATHS[index]
    return patch.apply(path, pristine_sources()[path])


class AccountMediaBrowserPatchTests(unittest.TestCase):
    def test_all_pinned_targets_apply_once_and_fail_closed_on_reapplication(self):
        for path in patch.PATHS:
            source = pristine_sources()[path]
            output = patch.apply(path, source)
            self.assertNotEqual(output, source)
            with self.assertRaises(ValueError): patch.apply(path, output)

    def test_every_addition_exists_and_modules_remain_bounded(self):
        for path in {**common.ADDITIONS, **patch.ADDITIONS}.values():
            self.assertTrue(path.is_file(), str(path))
            self.assertLessEqual(len(path.read_text().splitlines()), 400)

    def test_physical_cache_stays_native_and_all_callbacks_get_one_default(self):
        output = translated(0)
        self.assertIn("current_snapshot_[static_cast<size_t>(type)] = new_snapshot;", output)
        self.assertIn("auto account_snapshot = current_snapshot_;", output)
        self.assertIn("AccountMediaDefaultDevices(\n              static_cast<MediaDeviceType>(index)", output)
        self.assertIn("std::move(request.callback).Run(current_snapshot_);", output)

    def test_enumeration_and_devicechange_share_the_projected_public_identity(self):
        output = translated(0)
        for token in ("AccountMediaExposedDeviceInfo(static_cast<MediaDeviceType>(i)",
                      "AccountMediaExposedDeviceInfo(MediaDeviceType::kMediaAudioOutput",
                      "AccountMediaExposedDevices(type, enumeration[static_cast<size_t>(type)])",
                      "AccountMediaAvailabilityChanged(type, old_snapshot, new_snapshot)"):
            self.assertIn(token, output)
        self.assertIn("if (devices_changed || salt_reset)", output)
        self.assertIn("need_update_device_change_subscribers = cache_is_populated_[static_cast<size_t>(type)] &&", output)

    def test_real_chromium_preferences_are_applied_before_the_one_device_projection(self):
        output = translated(0)
        self.assertLess(output.index("PreferenceRankVideoDeviceInfos("),
                        output.index("AccountMediaRememberPreferredDevice(type, ranked_enumeration[index])"))
        self.assertLess(output.index("AccountMediaRememberPreferredDevice(type, ranked_enumeration[index])"),
                        output.index("std::move(callback).Run(ranked_enumeration);"))
        self.assertIn("blink::AccountMediaProfileConfigured() && !request.account_rank_before_filter", output)
        self.assertIn("request_id, true);", output)
        header = translated(5)
        self.assertIn("uint64_t request_id = 0);", header)
        self.assertIn("void EnumerateDevicesInternal(", header)

    def test_public_capabilities_are_fixed_but_internal_formats_and_audio_are_native(self):
        manager, dispatcher = translated(0), translated(1)
        self.assertIn("AccountMediaPublicAudioCapabilities(capabilities.get());", manager)
        self.assertIn("AccountMediaPublicVideoCapabilities(capabilities.get());", manager)
        self.assertNotIn("AccountMediaPublicVideoCapabilities", dispatcher)
        self.assertNotIn("AccountMediaPublicAudioCapabilities", dispatcher)
        self.assertIn("capabilities_ptr->parameters = capabilities.parameters;", dispatcher)
        self.assertIn("*raw_id, try_in_use_first", dispatcher)

    def test_virtual_capture_constraints_resolve_before_native_os_open(self):
        output = translated(2)
        self.assertIn("AccountMediaResolveDeviceId(type, salt_and_origin, requested, defaults)", output)
        self.assertIn("device_ids->push_back(defaults.front().device_id);", output)
        self.assertIn("device.set_session_id(GetDeviceManager(device.type)->Open(device));", output)
        self.assertLess(output.index("GetDeviceManager(device.type)->Open(device)"),
                        output.index("TranslateDeviceIdToSourceId(request, &device);"))

    def test_removed_physical_devices_and_capture_reuse_cannot_alias_each_other(self):
        output = translated(2)
        self.assertIn("*raw != media_device_info.device_id", output)
        self.assertIn("*raw != new_device.id", output)
        self.assertIn("is_account_device ? account_candidate.name : new_device.name", output)
        self.assertIn("AccountMediaTranslateStreamDevice(request->salt_and_origin, device)", output)
        self.assertIn("request->SetAudioRawId(account_physical_id);", output)
        self.assertIn("request->SetVideoRawId(account_physical_id);", output)

    def test_hmac_reverse_mapping_is_kind_aware_and_never_returns_a_virtual_os_id(self):
        output = translated(3)
        self.assertIn("AccountMediaDeviceMatches(type, salt_and_origin, source_id", output)
        self.assertIn("base::BindOnce(std::move(callback), device.device_id)", output)
        self.assertIn("GetHMACForRawMediaDeviceID(", output)

    def test_output_keeps_stock_permissions_and_system_default_routing(self):
        output = translated(4)
        self.assertIn("if (!has_access)", output)
        self.assertIn("MediaDevicesPermissionChecker().CheckPermissionOnUIThread", output)
        self.assertIn("physical_output,", output)
        self.assertIn("AccountMediaDeviceMatches(MediaDeviceType::kMediaAudioOutput", output)
        dispatcher = translated(1)
        self.assertIn("HasTransientUserActivation()", dispatcher)
        self.assertIn("AccountMediaExposedDeviceInfo(\n      MediaDeviceType::kMediaAudioOutput, device_info)", dispatcher)
        aec = translated(6)
        self.assertIn("AccountMediaDeviceMatches(MediaDeviceType::kMediaAudioOutput", aec)
        self.assertIn("MediaDevicesPermissionChecker().CheckPermissionOnUIThread", aec)

    def test_no_fake_capture_network_or_command_line_seed_is_added(self):
        for path in list(common.ADDITIONS.values()) + list(patch.ADDITIONS.values()):
            source = path.read_text()
            for token in ("--", "CommandLine", "GetSwitch", "getenv", "http://", "https://claude", "CreateFake"):
                self.assertNotIn(token, source, str(path))


if __name__ == "__main__":
    unittest.main()
