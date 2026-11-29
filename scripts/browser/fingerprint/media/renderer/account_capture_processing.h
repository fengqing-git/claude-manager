// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef MEDIA_WEBRTC_ACCOUNT_CAPTURE_PROCESSING_H_
#define MEDIA_WEBRTC_ACCOUNT_CAPTURE_PROCESSING_H_
#include "media/base/audio_parameters.h"
#include "third_party/webrtc/modules/audio_processing/include/audio_processing.h"
namespace media {
inline void ConfigureAccountCaptureProcessing(
    const AudioParameters& input,
    webrtc::AudioProcessing::Config& config) {
  if (!(input.effects() & AudioParameters::ACCOUNT_ISOLATED_CAPTURE)) {
    return;
  }
  config.gain_controller1.enabled = false;
  config.gain_controller1.analog_gain_controller.enabled = false;
  config.gain_controller2.input_volume_controller.enabled = false;
}
}  // namespace media
#endif
