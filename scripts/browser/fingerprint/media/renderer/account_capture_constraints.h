// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_CAPTURE_CONSTRAINTS_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_CAPTURE_CONSTRAINTS_H_
#include "third_party/blink/renderer/modules/mediastream/media_constraints.h"
#include "third_party/blink/renderer/modules/mediastream/media_stream_constraints_util.h"
#include "third_party/blink/renderer/platform/mediastream/media_stream_audio_processor_options.h"
namespace blink {
struct AccountCaptureConstraints {
  MediaConstraints constraints;
  const char* failed = nullptr;
};
MODULES_EXPORT AccountCaptureConstraints
NormalizeAccountCaptureConstraints(const MediaConstraints& constraints,
                                   bool video);
MODULES_EXPORT Vector<EchoCancellationMode> AccountAudioEchoCapabilities();
MODULES_EXPORT VideoCaptureSettings
AccountVideoCaptureSettings(const VideoCaptureSettings& settings);
}  // namespace blink
#endif
