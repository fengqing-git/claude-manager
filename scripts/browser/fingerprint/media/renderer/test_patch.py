"""Offline source contracts for native capture; never launch or grant devices."""
from pathlib import Path
import unittest

from . import patch
from .edits import once
from .baseline import recorded_overlay

SOURCE = Path(__file__).resolve().parents[5] / "target/browser-engine/macos-arm64/src"


def changed(suffix):
    name = next(name for name in patch.PATHS if name.endswith(suffix))
    return recorded_overlay()[1][name]


class CaptureRecipeTests(unittest.TestCase):
    def test_all_pinned_capture_entry_points_are_transformed_and_modules_exist(self):
        self.assertEqual(len(patch.PATHS), len(set(patch.PATHS)))
        for name in patch.PATHS:
            before = recorded_overlay()[0][name]
            self.assertNotEqual(before, recorded_overlay()[1][name], name)
        for destination, file in patch.ADDITIONS.items():
            self.assertTrue(file.is_file(), destination)
            self.assertLessEqual(len(file.read_text().splitlines()), 400, destination)

    def test_native_device_type_gates_exclude_remote_webaudio_and_display_streams(self):
        self.assertIn("device().type == mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE", changed("media_stream_audio_source.cc"))
        self.assertIn("device().type == mojom::MediaStreamType::DEVICE_VIDEO_CAPTURE", changed("media_stream_video_source.cc"))
        self.assertIn("stream_type == mojom::blink::MediaStreamType::DEVICE_AUDIO_CAPTURE", changed("media_stream_constraints_util_audio.cc"))
        guard = (patch.HERE / "account_capture_capabilities.cc").read_text()
        self.assertIn("source->is_local_source()", guard)
        self.assertIn("source->device().type == mojom::MediaStreamType::DEVICE_VIDEO_CAPTURE", guard)

    def test_audio_data_and_settings_share_the_real_converter_and_fail_closed(self):
        source = changed("media_stream_audio_track.cc")
        self.assertIn("account_capture_->Push(audio_bus", source)
        self.assertIn("AccountAudioCapture::OutputFormat()", source)
        self.assertIn("account_microphone_ && !account_capture_", source)
        self.assertIn("account_capture_error_.Run()", source)
        native = (patch.HERE / "account_audio_capture.cc").read_text()
        self.assertIn("converter_->Convert(output_bus_.get())", native)
        self.assertIn("fifo_->Consume(audio, 0, audio->frames())", native)
        self.assertNotIn("std::sin", native)

    def test_original_gum_track_uses_the_source_factory_with_the_component_id(self):
        source = changed("user_media_processor.cc")
        begin = source.index("MediaStreamComponent* UserMediaProcessor::CreateAudioTrack(")
        body = source[begin:source.index("void UserMediaProcessor::OnCreateNativeTracksCompleted", begin)]
        self.assertEqual(body.count("CreateCanonicalUuidString()"), 1)
        self.assertIn("audio_source->CreateMediaStreamAudioTrack(track_id.Utf8())", body)
        self.assertIn("MediaStreamComponentImpl>(track_id, source,", body)
        self.assertIn("audio_source->is_local_source()", body)
        self.assertIn("audio_source->device().type == mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE", body)
        self.assertIn(": std::make_unique<MediaStreamAudioTrack>(true /* is_local_track */)", body)
        name = next(p for p in patch.PATHS if p.endswith("media_stream_audio_source.cc"))
        original = recorded_overlay()[0][name]
        updated = changed("media_stream_audio_source.cc")
        begin = "media::AudioParameters MediaStreamAudioSource::GetAudioParameters() const {"
        self.assertEqual(original[original.index(begin):original.index("bool MediaStreamAudioSource::RenderToAssociatedSinkEnabled")],
                         updated[updated.index(begin):updated.index("bool MediaStreamAudioSource::RenderToAssociatedSinkEnabled")])

    def test_camera_cadence_stops_on_last_track_source_stop_and_conversion_error(self):
        source = changed("video_track_adapter.cc")
        self.assertIn("if (adapters_.empty()) account_capture_.reset();", source)
        start = source.index("void VideoTrackAdapter::StopFrameMonitoringOnVideoTaskRunner()")
        self.assertIn("account_capture_.reset();", source[start:source.index("void VideoTrackAdapter::SetSourceFrameSizeOnVideoTaskRunner", start)])
        self.assertIn("account_capture_failed_ = true", source)
        self.assertIn("account_capture_error_.Run()", source)
        self.assertIn("MediaStreamVideoSource::StopSource", changed("media_stream_video_source.cc"))

    def test_canonical_camera_pixels_use_real_color_rotation_and_materialized_dimensions(self):
        native = (patch.HERE / "account_camera_capture.cc").read_text()
        self.assertIn("source_pixels.readPixels(srgb_info", native)
        self.assertIn("SkColorSpace::MakeSRGB()", native)
        self.assertIn("converter.ConvertAndScale(*srgb, *output)", native)
        self.assertIn("libyuv::ARGBRotate", native)
        self.assertIn("libyuv::ARGBMirror", native)
        self.assertIn("origin_timestamp_ + offset", native)
        self.assertIn("frame->metadata().frame_duration", native)
        self.assertIn("arrival_time_ > base::Seconds(2)", native)

    def test_photos_take_adapted_frames_and_never_forward_managed_photo_options(self):
        source = changed("image_capture.cc")
        begin = source.index("ScriptPromise<Blob> ImageCapture::takePhoto(")
        end = source.index("ScriptPromise<ImageBitmap> ImageCapture::grabFrame(", begin)
        body = source[begin:end]
        self.assertLess(body.index("AccountTakePhoto("), body.index("service_->SetPhotoOptions("))
        self.assertIn("false, AccountPhotoState()", source)
        self.assertIn("resolver->DowncastTo<IDLUndefined>()->Resolve()", source)
        native = (patch.HERE / "account_capture_photo.cc").read_text()
        self.assertIn("grabber.GrabFrame(component", native)
        self.assertIn("ImageDataBuffer::Create", native)
        self.assertNotIn("service_->TakePhoto", native)

    def test_missing_or_ambiguous_patch_anchor_fails_before_integration(self):
        for source in ("missing", "anchor anchor"):
            with self.assertRaises(ValueError):
                once(source, "anchor", "managed capture")
        with self.assertRaises(ValueError):
            patch.apply("content/browser/not-in-this-recipe.cc", "")

    def test_software_audio_controls_cannot_write_device_noise_or_hardware_volume(self):
        stream = changed("processed_local_audio_source.cc")
        self.assertIn("!(audio_capture_params.effects() & media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE)", stream)
        self.assertIn("new_volume && !(device().input.effects() & media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE)", stream)
        apple = changed("audio_low_latency_input.cc")
        start = apple.index("  if (!use_voice_processing_ &&")
        self.assertLess(apple.index("AudioParameters::ACCOUNT_ISOLATED_CAPTURE", start),
                        apple.index("manager_->SuppressNoiseReduction", start))
        layout = changed("user_media_processor.cc")
        self.assertIn("account_microphone ? *processing_layout : processing_layout", layout)
        self.assertIn("MediaStreamAudioProcessingLayout::MakeForAccountDevice", layout)
        self.assertIn("ConfigureAccountCaptureProcessing(input_format, config)", changed("audio_processor.cc"))
        selector = changed("media_stream_constraints_util_audio.cc")
        self.assertIn("device_parameters_.set_effects(media::AudioParameters::NO_EFFECTS)", selector)
        self.assertIn("!(AccountMediaProfileConfigured() && api == AudioCaptureApi::kGumMicrophone)", selector)

    def test_output_selection_uses_the_same_existing_alias_without_changing_permissions(self):
        source = changed("media_devices.cc")
        begin = source.index("void MediaDevices::OnSelectAudioOutputResult(")
        body = source[begin:source.index("\n}", begin)]
        self.assertIn("AccountMediaDeviceLabel(*account, device_id,", body)
        self.assertIn("device_id, device_label,", body)
        self.assertIn("resolver->Resolve(media_device_info, AudioOutputSelectionResult::kSuccess)", body)
        original = recorded_overlay()[0][next(p for p in patch.PATHS if p.endswith("media_devices.cc"))]
        start = "MediaDevices::selectAudioOutput("
        self.assertEqual(original[original.index(start):original.index("void MediaDevices::OnSelectAudioOutputResult(")],
                         source[source.index(start):begin])


if __name__ == "__main__":
    unittest.main()
