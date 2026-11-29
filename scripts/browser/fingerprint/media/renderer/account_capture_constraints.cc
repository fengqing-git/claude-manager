// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/mediastream/account_capture_constraints.h"

#include <array>

#include "build/build_config.h"
#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
#include "third_party/blink/renderer/platform/runtime_enabled_features.h"
namespace blink {
namespace {
const char* Failure(const MediaTrackConstraintSetPlatform& set, bool video) {
  if (video) {
    if (!set.width.Matches(kAccountVideoWidth)) {
      return set.width.GetName();
    }
    if (!set.height.Matches(kAccountVideoHeight)) {
      return set.height.GetName();
    }
    if (!set.frame_rate.Matches(kAccountVideoFrameRate)) {
      return set.frame_rate.GetName();
    }
    if (!set.aspect_ratio.Matches(double{kAccountVideoWidth} /
                                  kAccountVideoHeight)) {
      return set.aspect_ratio.GetName();
    }
    if (!set.facing_mode.Matches(String())) {
      return set.facing_mode.GetName();
    }
    if (!set.resize_mode.Matches(String("crop-and-scale"))) {
      return set.resize_mode.GetName();
    }
    const std::array<const BaseConstraint*, 12> properties = {
        &set.pan,           &set.tilt,
        &set.zoom,          &set.exposure_compensation,
        &set.exposure_time, &set.color_temperature,
        &set.iso,           &set.brightness,
        &set.contrast,      &set.saturation,
        &set.sharpness,     &set.focus_distance};
    for (const BaseConstraint* property : properties) {
      if (property->HasMandatory()) {
        return property->GetName();
      }
    }
    if (!set.torch.Matches(false)) {
      return set.torch.GetName();
    }
    if (!set.background_blur.Matches(false)) {
      return set.background_blur.GetName();
    }
    if (!set.background_segmentation_mask.Matches(false)) {
      return set.background_segmentation_mask.GetName();
    }
    if (!set.eye_gaze_correction.Matches(false)) {
      return set.eye_gaze_correction.GetName();
    }
    if (!set.face_framing.Matches(false)) {
      return set.face_framing.GetName();
    }
  } else {
    if (set.echo_cancellation.HasExactString() &&
        set.echo_cancellation.ExactString() != "remote-only") {
      return set.echo_cancellation.GetName();
    }
    if (!set.sample_rate.Matches(kAccountAudioSampleRate)) {
      return set.sample_rate.GetName();
    }
    if (!set.channel_count.Matches(kAccountAudioChannelCount)) {
      return set.channel_count.GetName();
    }
    if (!set.sample_size.Matches(16)) {
      return set.sample_size.GetName();
    }
    if (!set.latency.Matches(double{kAccountAudioFramesPerBuffer} /
                             kAccountAudioSampleRate)) {
      return set.latency.GetName();
    }
    if (!set.voice_isolation.Matches(false)) {
      return set.voice_isolation.GetName();
    }
  }
  return nullptr;
}
void Strip(MediaTrackConstraintSetPlatform& set, bool video) {
  if (video) {
    set.width.ResetToUnconstrained();
    set.height.ResetToUnconstrained();
    set.frame_rate.ResetToUnconstrained();
    set.aspect_ratio.ResetToUnconstrained();
    set.facing_mode.ResetToUnconstrained();
    set.resize_mode.ResetToUnconstrained();
    set.pan.ResetToUnconstrained();
    set.tilt.ResetToUnconstrained();
    set.zoom.ResetToUnconstrained();
    set.exposure_compensation.ResetToUnconstrained();
    set.exposure_time.ResetToUnconstrained();
    set.color_temperature.ResetToUnconstrained();
    set.iso.ResetToUnconstrained();
    set.brightness.ResetToUnconstrained();
    set.contrast.ResetToUnconstrained();
    set.saturation.ResetToUnconstrained();
    set.sharpness.ResetToUnconstrained();
    set.focus_distance.ResetToUnconstrained();
    set.torch.ResetToUnconstrained();
    set.background_blur.ResetToUnconstrained();
    set.background_segmentation_mask.ResetToUnconstrained();
    set.eye_gaze_correction.ResetToUnconstrained();
    set.face_framing.ResetToUnconstrained();
  } else {
    if (set.echo_cancellation.HasIdealString() &&
        set.echo_cancellation.IdealString() != "remote-only") {
      auto echo = set.echo_cancellation;
      set.echo_cancellation.ResetToUnconstrained();
      if (echo.HasExactBoolean()) {
        set.echo_cancellation.SetExactBoolean(echo.ExactBoolean());
      }
      if (echo.HasExactString()) {
        set.echo_cancellation.SetExactString(echo.ExactString());
      }
      if (echo.HasIdealBoolean()) {
        set.echo_cancellation.SetIdealBoolean(echo.IdealBoolean());
      }
    }
    set.sample_rate.ResetToUnconstrained();
    set.channel_count.ResetToUnconstrained();
    set.sample_size.ResetToUnconstrained();
    set.latency.ResetToUnconstrained();
    set.voice_isolation.ResetToUnconstrained();
  }
}
}  // namespace
Vector<EchoCancellationMode> AccountAudioEchoCapabilities() {
  Vector<EchoCancellationMode> result{EchoCancellationMode::kBrowserDecides,
                                      EchoCancellationMode::kDisabled};
#if !BUILDFLAG(IS_ANDROID) && !BUILDFLAG(IS_IOS)
  if (RuntimeEnabledFeatures::GetUserMediaEchoCancellationModesEnabled()) {
    result.push_back(EchoCancellationMode::kRemoteOnly);
  }
#endif
  return result;
}
AccountCaptureConstraints NormalizeAccountCaptureConstraints(
    const MediaConstraints& constraints,
    bool video) {
  AccountCaptureConstraints result;
  MediaTrackConstraintSetPlatform basic = constraints.Basic();
  result.failed = Failure(basic, video);
  if (result.failed) {
    return result;
  }
  Strip(basic, video);
  Vector<MediaTrackConstraintSetPlatform> advanced;
  for (const auto& original : constraints.Advanced()) {
    if (Failure(original, video)) {
      continue;
    }
    auto candidate = original;
    Strip(candidate, video);
    advanced.push_back(std::move(candidate));
  }
  result.constraints.Initialize(basic, advanced);
  return result;
}
VideoCaptureSettings AccountVideoCaptureSettings(
    const VideoCaptureSettings& settings) {
  if (!settings.HasValue()) {
    return settings;
  }
  return VideoCaptureSettings(
      settings.device_id(), settings.capture_params(),
      settings.noise_reduction(), settings.track_adapter_settings(),
      settings.min_frame_rate(), settings.max_frame_rate());
}
}  // namespace blink
