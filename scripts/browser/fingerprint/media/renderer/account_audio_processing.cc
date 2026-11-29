// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "base/check.h"
#include "media/base/audio_parameters.h"
#include "third_party/blink/renderer/modules/mediastream/media_stream_audio_processing_layout.h"
namespace blink {
MediaStreamAudioProcessingLayout
MediaStreamAudioProcessingLayout::MakeForAccountDevice(
    const AudioProcessingProperties& requested,
    int physical_effects,
    int channels) {
  CHECK(requested.echo_cancellation_mode != EchoCancellationMode::kAll);
  auto properties = requested;
  properties.voice_isolation =
      AudioProcessingProperties::VoiceIsolationType::kVoiceIsolationDisabled;
  const bool echo =
      properties.echo_cancellation_mode != EchoCancellationMode::kDisabled;
  media::AudioProcessingSettings settings;
  settings.echo_cancellation = echo;
  settings.noise_suppression = properties.noise_suppression;
  settings.automatic_gain_control = properties.auto_gain_control;
  settings.multi_channel_capture_processing = channels > 1;
  settings.use_loopback_aec_reference = false;
#if BUILDFLAG(CHROME_WIDE_ECHO_CANCELLATION)
  settings.voice_isolation = false;
#endif
  return MediaStreamAudioProcessingLayout(
      properties,
      EchoCanceller(echo ? EchoCanceller::Type::kPeerConnection
                         : EchoCanceller::Type::kNone),
      media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE, settings);
}
}  // namespace blink
