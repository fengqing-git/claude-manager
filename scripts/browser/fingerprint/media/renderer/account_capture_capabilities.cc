// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/mediastream/account_capture_capabilities.h"

#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
#include "third_party/blink/public/web/modules/mediastream/media_stream_video_source.h"
#include "third_party/blink/renderer/bindings/core/v8/v8_union_boolean_string.h"
#include "third_party/blink/renderer/bindings/modules/v8/v8_double_range.h"
#include "third_party/blink/renderer/bindings/modules/v8/v8_long_range.h"
#include "third_party/blink/renderer/bindings/modules/v8/v8_media_track_capabilities.h"
#include "third_party/blink/renderer/modules/mediastream/account_capture_constraints.h"
#include "third_party/blink/renderer/modules/mediastream/media_stream_constraints_util_audio.h"
#include "third_party/blink/renderer/platform/mediastream/media_stream_audio_source.h"
#include "third_party/blink/renderer/platform/mediastream/media_stream_component.h"
namespace blink {
namespace {
LongRange* Integer(int value) {
  auto* range = LongRange::Create();
  range->setMin(value);
  range->setMax(value);
  return range;
}
DoubleRange* Number(double value) {
  auto* range = DoubleRange::Create();
  range->setMin(value);
  range->setMax(value);
  return range;
}
}  // namespace
bool IsAccountCamera(const MediaStreamComponent* component) {
  if (!AccountMediaProfileConfigured() || !component ||
      component->GetSourceType() != MediaStreamSource::kTypeVideo) {
    return false;
  }
  const auto* source = static_cast<MediaStreamVideoSource*>(
      component->Source()->GetPlatformSource());
  return source &&
         source->device().type == mojom::MediaStreamType::DEVICE_VIDEO_CAPTURE;
}
bool IsAccountMicrophone(const MediaStreamComponent* component) {
  if (!AccountMediaProfileConfigured() || !component ||
      component->GetSourceType() != MediaStreamSource::kTypeAudio) {
    return false;
  }
  const auto* source = MediaStreamAudioSource::From(component->Source());
  return source && source->is_local_source() &&
         source->device().type == mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE;
}
void AccountCaptureCapabilities(MediaTrackCapabilities* capabilities,
                                bool video) {
  if (video) {
    capabilities->setWidth(Integer(kAccountVideoWidth));
    capabilities->setHeight(Integer(kAccountVideoHeight));
    capabilities->setFrameRate(Number(kAccountVideoFrameRate));
    capabilities->setAspectRatio(
        Number(double{kAccountVideoWidth} / kAccountVideoHeight));
    capabilities->setFacingMode({});
    capabilities->setResizeMode({"crop-and-scale"});
  } else {
    capabilities->setChannelCount(Integer(kAccountAudioChannelCount));
    capabilities->setSampleRate(Integer(kAccountAudioSampleRate));
    capabilities->setSampleSize(Integer(16));
    capabilities->setLatency(
        Number(double{kAccountAudioFramesPerBuffer} / kAccountAudioSampleRate));
    capabilities->setVoiceIsolation({false});
    HeapVector<Member<V8UnionBooleanOrString>> echo;
    for (const auto mode : AccountAudioEchoCapabilities()) {
      echo.push_back(EchoCancellationModeToBooleanOrString(mode));
    }
    capabilities->setEchoCancellation(std::move(echo));
    capabilities->setNoiseSuppression({true, false});
    capabilities->setAutoGainControl({true, false});
  }
}
void AccountCapturePlatformCapabilities(
    MediaStreamSource::Capabilities& capabilities,
    bool video) {
  if (video) {
    capabilities.width = {kAccountVideoWidth, kAccountVideoWidth};
    capabilities.height = {kAccountVideoHeight, kAccountVideoHeight};
    capabilities.frame_rate = {kAccountVideoFrameRate, kAccountVideoFrameRate};
    const double ratio = double{kAccountVideoWidth} / kAccountVideoHeight;
    capabilities.aspect_ratio = {ratio, ratio};
    capabilities.facing_mode = MediaStreamTrackPlatform::FacingMode::kNone;
  } else {
    capabilities.channel_count = {kAccountAudioChannelCount,
                                  kAccountAudioChannelCount};
    capabilities.sample_rate = {kAccountAudioSampleRate,
                                kAccountAudioSampleRate};
    capabilities.sample_size = {16, 16};
    const double latency =
        double{kAccountAudioFramesPerBuffer} / kAccountAudioSampleRate;
    capabilities.latency = {latency, latency};
    capabilities.voice_isolation = {false};
    capabilities.echo_cancellation = AccountAudioEchoCapabilities();
    capabilities.noise_suppression = {true, false};
    capabilities.auto_gain_control = {true, false};
  }
}
}  // namespace blink
