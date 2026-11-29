// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_CAPTURE_CAPABILITIES_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_MEDIASTREAM_ACCOUNT_CAPTURE_CAPABILITIES_H_
#include "third_party/blink/renderer/modules/modules_export.h"
#include "third_party/blink/renderer/platform/mediastream/media_stream_source.h"
namespace blink {
class MediaStreamComponent;
class MediaTrackCapabilities;
MODULES_EXPORT bool IsAccountCamera(const MediaStreamComponent* component);
MODULES_EXPORT bool IsAccountMicrophone(const MediaStreamComponent* component);
MODULES_EXPORT void AccountCaptureCapabilities(
    MediaTrackCapabilities* capabilities,
    bool video);
MODULES_EXPORT void AccountCapturePlatformCapabilities(
    MediaStreamSource::Capabilities& capabilities,
    bool video);
}  // namespace blink
#endif
