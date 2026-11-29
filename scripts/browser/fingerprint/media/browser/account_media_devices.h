// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#ifndef CONTENT_BROWSER_MEDIA_ACCOUNT_MEDIA_DEVICES_H_
#define CONTENT_BROWSER_MEDIA_ACCOUNT_MEDIA_DEVICES_H_

#include <optional>
#include <string>

#include "content/common/content_export.h"
#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
#include "third_party/blink/public/common/mediastream/media_devices.h"
#include "third_party/blink/public/common/mediastream/media_stream_request.h"
#include "third_party/blink/public/mojom/mediastream/media_devices.mojom.h"

namespace content {

class MediaDeviceSaltAndOrigin;

CONTENT_EXPORT blink::WebMediaDeviceInfoArray AccountMediaDefaultDevices(
    blink::mojom::MediaDeviceType type,
    const blink::WebMediaDeviceInfoArray& devices);
CONTENT_EXPORT void AccountMediaRememberPreferredDevice(
    blink::mojom::MediaDeviceType type,
    const blink::WebMediaDeviceInfoArray& ranked_devices);
CONTENT_EXPORT blink::WebMediaDeviceInfo AccountMediaExposedDeviceInfo(
    blink::mojom::MediaDeviceType type,
    const blink::WebMediaDeviceInfo& device);
CONTENT_EXPORT blink::WebMediaDeviceInfoArray AccountMediaExposedDevices(
    blink::mojom::MediaDeviceType type,
    const blink::WebMediaDeviceInfoArray& devices);
CONTENT_EXPORT std::string AccountMediaDeviceHmac(
    blink::mojom::MediaDeviceType type,
    const MediaDeviceSaltAndOrigin& salt,
    const std::string& raw_device_id);
CONTENT_EXPORT std::string AccountMediaGroupHmac(
    const MediaDeviceSaltAndOrigin& salt,
    const std::string& raw_group_id);
CONTENT_EXPORT bool AccountMediaDeviceMatches(
    blink::mojom::MediaDeviceType type,
    const MediaDeviceSaltAndOrigin& salt,
    const std::string& hashed_id,
    const std::string& raw_device_id);
CONTENT_EXPORT std::optional<std::string> AccountMediaResolveDeviceId(
    blink::mojom::MediaDeviceType type,
    const MediaDeviceSaltAndOrigin& salt,
    const std::string& hashed_id,
    const blink::WebMediaDeviceInfoArray& devices);
CONTENT_EXPORT bool AccountMediaAvailabilityChanged(
    blink::mojom::MediaDeviceType type,
    const blink::WebMediaDeviceInfoArray& before,
    const blink::WebMediaDeviceInfoArray& after);
CONTENT_EXPORT bool AccountMediaTranslateStreamDevice(
    const MediaDeviceSaltAndOrigin& salt,
    blink::MediaStreamDevice* device);
CONTENT_EXPORT void AccountMediaPublicAudioCapabilities(
    blink::mojom::AudioInputDeviceCapabilities* capabilities);
CONTENT_EXPORT void AccountMediaPublicVideoCapabilities(
    blink::mojom::VideoInputDeviceCapabilities* capabilities);

}  // namespace content

#endif
