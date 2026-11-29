// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "content/browser/media/account_media_devices.h"

#include <algorithm>
#include <array>

#include "base/check.h"
#include "base/no_destructor.h"
#include "base/synchronization/lock.h"
#include "content/browser/media/media_devices_util.h"
#include "media/audio/audio_device_description.h"
#include "media/base/audio_parameters.h"
#include "media/base/channel_layout.h"
#include "media/capture/video_capture_types.h"
#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"

namespace content {
namespace {

using Kind = blink::AccountMediaDeviceKind;
using Type = blink::mojom::MediaDeviceType;

struct PreferredDevices {
  base::Lock lock;
  std::array<std::optional<std::string>, 3> ids;
};

PreferredDevices& Preferences() {
  static base::NoDestructor<PreferredDevices> preferences;
  return *preferences;
}

Kind KindFor(Type type) {
  switch (type) {
    case Type::kMediaAudioInput:
      return Kind::kAudioInput;
    case Type::kMediaVideoInput:
      return Kind::kVideoInput;
    case Type::kMediaAudioOutput:
      return Kind::kAudioOutput;
    case Type::kNumMediaDeviceTypes:
      CHECK(false);
  }
  CHECK(false);
}

}  // namespace

blink::WebMediaDeviceInfoArray AccountMediaDefaultDevices(
    Type type,
    const blink::WebMediaDeviceInfoArray& devices) {
  if (!blink::AccountMediaProfileConfigured()) {
    return devices;
  }
  CHECK(type == Type::kMediaAudioInput || type == Type::kMediaVideoInput ||
        type == Type::kMediaAudioOutput);
  auto selected = devices.end();
  {
    auto& preferences = Preferences();
    base::AutoLock guard(preferences.lock);
    const auto& preferred = preferences.ids[static_cast<size_t>(KindFor(type))];
    if (preferred) {
      selected = std::ranges::find(devices, *preferred,
                                   &blink::WebMediaDeviceInfo::device_id);
    }
  }
  if (selected == devices.end() && type != Type::kMediaVideoInput) {
    selected = std::ranges::find(
        devices, media::AudioDeviceDescription::kDefaultDeviceId,
        &blink::WebMediaDeviceInfo::device_id);
  }
  if (selected == devices.end()) {
    selected = std::ranges::find_if(devices, [type](const auto& device) {
      return !device.device_id.empty() &&
             (type == Type::kMediaVideoInput ||
              device.device_id !=
                  media::AudioDeviceDescription::kCommunicationsDeviceId);
    });
  }
  return selected == devices.end() ? blink::WebMediaDeviceInfoArray()
                                   : blink::WebMediaDeviceInfoArray{*selected};
}

void AccountMediaRememberPreferredDevice(
    Type type,
    const blink::WebMediaDeviceInfoArray& ranked_devices) {
  if (!blink::AccountMediaProfileConfigured()) {
    return;
  }
  const auto selected = std::ranges::find_if(
      ranked_devices,
      [](const auto& device) { return !device.device_id.empty(); });
  auto& preferences = Preferences();
  base::AutoLock guard(preferences.lock);
  preferences.ids[static_cast<size_t>(KindFor(type))] =
      selected == ranked_devices.end()
          ? std::nullopt
          : std::make_optional(selected->device_id);
}

blink::WebMediaDeviceInfo AccountMediaExposedDeviceInfo(
    Type type,
    const blink::WebMediaDeviceInfo& device) {
  if (!blink::AccountMediaProfileConfigured()) {
    return device;
  }
  if (device.device_id.empty()) {
    return blink::WebMediaDeviceInfo();
  }
  return blink::WebMediaDeviceInfo(
      blink::AccountMediaRawDeviceId(KindFor(type)),
      std::string(blink::AccountMediaDeviceLabel(KindFor(type))),
      blink::AccountMediaRawGroupId());
}

blink::WebMediaDeviceInfoArray AccountMediaExposedDevices(
    Type type,
    const blink::WebMediaDeviceInfoArray& devices) {
  auto result = AccountMediaDefaultDevices(type, devices);
  for (auto& device : result) {
    device = AccountMediaExposedDeviceInfo(type, device);
  }
  return result;
}

std::string AccountMediaDeviceHmac(Type type,
                                   const MediaDeviceSaltAndOrigin& salt,
                                   const std::string& raw_device_id) {
  return GetHMACForRawMediaDeviceID(
      salt, blink::AccountMediaProfileConfigured() && !raw_device_id.empty()
                ? blink::AccountMediaRawDeviceId(KindFor(type))
                : raw_device_id);
}

std::string AccountMediaGroupHmac(const MediaDeviceSaltAndOrigin& salt,
                                  const std::string& raw_group_id) {
  return GetHMACForRawMediaDeviceID(salt,
                                    blink::AccountMediaProfileConfigured()
                                        ? blink::AccountMediaRawGroupId()
                                        : raw_group_id,
                                    true);
}

bool AccountMediaDeviceMatches(Type type,
                               const MediaDeviceSaltAndOrigin& salt,
                               const std::string& hashed_id,
                               const std::string& raw_device_id) {
  if (!blink::AccountMediaProfileConfigured()) {
    return DoesRawMediaDeviceIDMatchHMAC(salt, hashed_id, raw_device_id);
  }
  if (raw_device_id.empty() || hashed_id.empty()) {
    return false;
  }
  return (type != Type::kMediaVideoInput &&
          hashed_id == media::AudioDeviceDescription::kDefaultDeviceId) ||
         hashed_id == AccountMediaDeviceHmac(type, salt, raw_device_id);
}

std::optional<std::string> AccountMediaResolveDeviceId(
    Type type,
    const MediaDeviceSaltAndOrigin& salt,
    const std::string& hashed_id,
    const blink::WebMediaDeviceInfoArray& devices) {
  for (const auto& device : AccountMediaDefaultDevices(type, devices)) {
    if (AccountMediaDeviceMatches(type, salt, hashed_id, device.device_id)) {
      return device.device_id;
    }
  }
  return std::nullopt;
}

bool AccountMediaAvailabilityChanged(
    Type type,
    const blink::WebMediaDeviceInfoArray& before,
    const blink::WebMediaDeviceInfoArray& after) {
  return AccountMediaDefaultDevices(type, before).empty() !=
         AccountMediaDefaultDevices(type, after).empty();
}

bool AccountMediaTranslateStreamDevice(const MediaDeviceSaltAndOrigin& salt,
                                       blink::MediaStreamDevice* device) {
  if (!blink::AccountMediaProfileConfigured()) {
    return false;
  }
  Type type;
  if (device->type == blink::mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE) {
    type = Type::kMediaAudioInput;
  } else if (device->type ==
             blink::mojom::MediaStreamType::DEVICE_VIDEO_CAPTURE) {
    type = Type::kMediaVideoInput;
  } else {
    return false;
  }
  device->id = AccountMediaDeviceHmac(type, salt, device->id);
  device->name = std::string(blink::AccountMediaDeviceLabel(KindFor(type)));
  device->group_id = AccountMediaGroupHmac(salt, std::string());
  device->video_facing = media::MEDIA_VIDEO_FACING_NONE;
  device->video_control_support = media::VideoCaptureControlSupport();
  device->matched_output_device_id.reset();
  return true;
}

void AccountMediaPublicAudioCapabilities(
    blink::mojom::AudioInputDeviceCapabilities* capabilities) {
  if (!blink::AccountMediaProfileConfigured()) {
    return;
  }
  capabilities->parameters = media::AudioParameters(
      media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
      media::ChannelLayoutConfig::Mono(), blink::kAccountAudioSampleRate,
      blink::kAccountAudioFramesPerBuffer);
  capabilities->is_valid = capabilities->parameters.IsValid();
  capabilities->channels = blink::kAccountAudioChannelCount;
  capabilities->sample_rate = blink::kAccountAudioSampleRate;
  capabilities->latency = capabilities->parameters.GetBufferDuration();
}

void AccountMediaPublicVideoCapabilities(
    blink::mojom::VideoInputDeviceCapabilities* capabilities) {
  if (!blink::AccountMediaProfileConfigured()) {
    return;
  }
  capabilities->formats = {media::VideoCaptureFormat(
      gfx::Size(blink::kAccountVideoWidth, blink::kAccountVideoHeight),
      blink::kAccountVideoFrameRate, media::PIXEL_FORMAT_I420)};
  capabilities->control_support = media::VideoCaptureControlSupport();
  capabilities->facing_mode = blink::mojom::FacingMode::kNone;
  capabilities->availability.reset();
}

}  // namespace content
