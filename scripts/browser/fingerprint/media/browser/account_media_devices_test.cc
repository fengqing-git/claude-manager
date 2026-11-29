// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0

#include "content/browser/media/account_media_devices.h"

#include <set>
#include <utility>

#include "content/browser/media/media_devices_util.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"
#include "url/origin.h"

namespace content {
namespace {

using Type = blink::mojom::MediaDeviceType;

class AccountMediaDevicesTest : public testing::Test {
 protected:
  void SetUp() override {
    std::array<uint8_t, 32> seed;
    seed.fill(42);
    blink::ConfigureAccountMediaProfile(seed);
    for (Type type : {Type::kMediaAudioInput, Type::kMediaVideoInput,
                      Type::kMediaAudioOutput}) {
      AccountMediaRememberPreferredDevice(type, {});
    }
  }

  MediaDeviceSaltAndOrigin Salt(std::string frame = "frame-one",
                                std::string origin = "https://example.test") {
    return MediaDeviceSaltAndOrigin("device-salt",
                                    url::Origin::Create(GURL(origin)), frame);
  }

  blink::WebMediaDeviceInfo Info(std::string id,
                                 std::string label = "Hardware model") {
    return blink::WebMediaDeviceInfo(id, label, "physical-group",
                                     {true, true, true},
                                     blink::mojom::FacingMode::kEnvironment,
                                     media::CameraAvailability::kAvailable);
  }
};

TEST_F(AccountMediaDevicesTest, EveryKindHasAtMostOneRealBackingDefault) {
  const blink::WebMediaDeviceInfoArray devices = {
      Info("communications"), Info("physical-other"), Info("default"),
      Info("physical-last")};
  for (Type type : {Type::kMediaAudioInput, Type::kMediaAudioOutput}) {
    const auto selected = AccountMediaDefaultDevices(type, devices);
    ASSERT_EQ(selected.size(), 1u);
    EXPECT_EQ(selected[0].device_id, "default");
    EXPECT_EQ(selected[0].label, "Hardware model");
  }
  const auto video = AccountMediaDefaultDevices(
      Type::kMediaVideoInput, {Info("camera-one"), Info("camera-two")});
  ASSERT_EQ(video.size(), 1u);
  EXPECT_EQ(video[0].device_id, "camera-one");
}

TEST_F(AccountMediaDevicesTest, MissingHardwareNeverCreatesAVirtualDevice) {
  for (Type type : {Type::kMediaAudioInput, Type::kMediaVideoInput,
                    Type::kMediaAudioOutput}) {
    EXPECT_TRUE(AccountMediaDefaultDevices(type, {}).empty());
    EXPECT_TRUE(AccountMediaExposedDevices(type, {}).empty());
    EXPECT_FALSE(AccountMediaResolveDeviceId(type, Salt(), "default", {}));
  }
  EXPECT_TRUE(AccountMediaDefaultDevices(Type::kMediaAudioInput,
                                         {Info(""), Info("communications")})
                  .empty());
  EXPECT_EQ(AccountMediaDefaultDevices(Type::kMediaVideoInput,
                                       {Info("communications")})
                .size(),
            1u);
}

TEST_F(AccountMediaDevicesTest,
       ChromiumPreferredBackingIsSharedByEnumerationAndReverseSelection) {
  const blink::WebMediaDeviceInfoArray physical = {Info("camera-one"),
                                                   Info("camera-preferred")};
  AccountMediaRememberPreferredDevice(Type::kMediaVideoInput,
                                      {physical[1], physical[0]});
  const auto selected =
      AccountMediaDefaultDevices(Type::kMediaVideoInput, physical);
  ASSERT_EQ(selected.size(), 1u);
  EXPECT_EQ(selected[0].device_id, "camera-preferred");
  const auto public_id = AccountMediaDeviceHmac(Type::kMediaVideoInput, Salt(),
                                                "camera-preferred");
  EXPECT_EQ(AccountMediaResolveDeviceId(Type::kMediaVideoInput, Salt(),
                                        public_id, physical),
            "camera-preferred");
  EXPECT_EQ(AccountMediaDefaultDevices(Type::kMediaVideoInput, {physical[0]})[0]
                .device_id,
            "camera-one");
}

TEST_F(AccountMediaDevicesTest,
       AliasIdsAreKindSeparatedAndUseTheOriginalOriginSalt) {
  const auto salt = Salt();
  std::set<std::string> public_ids;
  for (const auto [type, kind] :
       {std::pair{Type::kMediaAudioInput,
                  blink::AccountMediaDeviceKind::kAudioInput},
        {Type::kMediaVideoInput, blink::AccountMediaDeviceKind::kVideoInput},
        {Type::kMediaAudioOutput,
         blink::AccountMediaDeviceKind::kAudioOutput}}) {
    const auto alias = blink::AccountMediaRawDeviceId(kind);
    const auto public_id = AccountMediaDeviceHmac(type, salt, "default");
    EXPECT_EQ(public_id, GetHMACForRawMediaDeviceID(salt, alias));
    EXPECT_NE(public_id, alias);
    EXPECT_NE(public_id, GetHMACForRawMediaDeviceID(salt, "physical-id"));
    EXPECT_NE(public_id,
              AccountMediaDeviceHmac(
                  type, Salt("frame-one", "https://other.test"), "default"));
    public_ids.insert(public_id);
  }
  EXPECT_EQ(public_ids.size(), 3u);
}

TEST_F(AccountMediaDevicesTest,
       VirtualSelectionCannotRecoverRealPhysicalIdsOrHiddenDevices) {
  const blink::WebMediaDeviceInfoArray devices = {Info("camera-one"),
                                                  Info("camera-hidden")};
  const auto salt = Salt();
  const auto virtual_id =
      AccountMediaDeviceHmac(Type::kMediaVideoInput, salt, "camera-one");
  EXPECT_EQ(AccountMediaResolveDeviceId(Type::kMediaVideoInput, salt,
                                        virtual_id, devices),
            "camera-one");
  for (const auto& id :
       {std::string("camera-one"), std::string("camera-hidden"),
        GetHMACForRawMediaDeviceID(salt, "camera-one"),
        GetHMACForRawMediaDeviceID(salt, "camera-hidden"),
        std::string("default")}) {
    EXPECT_FALSE(
        AccountMediaResolveDeviceId(Type::kMediaVideoInput, salt, id, devices));
  }
  EXPECT_EQ(AccountMediaResolveDeviceId(Type::kMediaAudioInput, salt, "default",
                                        {Info("microphone")}),
            "microphone");
  EXPECT_FALSE(AccountMediaResolveDeviceId(
      Type::kMediaAudioInput, salt, "communications", {Info("microphone")}));
}

TEST_F(AccountMediaDevicesTest,
       PublicMetadataAndPermissionRedactionRemainConsistent) {
  const auto actual = Info("camera-one", "Camera serial 123");
  const auto exposed =
      AccountMediaExposedDeviceInfo(Type::kMediaVideoInput, actual);
  EXPECT_EQ(exposed.label, "Camera");
  EXPECT_NE(exposed.device_id, actual.device_id);
  EXPECT_NE(exposed.group_id, actual.group_id);
  EXPECT_FALSE(exposed.video_control_support.pan);
  EXPECT_FALSE(exposed.video_control_support.tilt);
  EXPECT_FALSE(exposed.video_control_support.zoom);
  EXPECT_EQ(exposed.video_facing, blink::mojom::FacingMode::kNone);
  EXPECT_FALSE(exposed.availability);
  const auto invalid = AccountMediaExposedDeviceInfo(
      Type::kMediaVideoInput, Info("", "Hidden hardware"));
  EXPECT_TRUE(invalid.label.empty());
  EXPECT_TRUE(invalid.group_id.empty());
  const auto public_info = TranslateMediaDeviceInfo(true, Salt(), exposed);
  const auto hidden = TranslateMediaDeviceInfo(false, Salt(), exposed);
  EXPECT_EQ(
      public_info.device_id,
      AccountMediaDeviceHmac(Type::kMediaVideoInput, Salt(), actual.device_id));
  EXPECT_EQ(public_info.group_id,
            AccountMediaGroupHmac(Salt(), actual.group_id));
  EXPECT_TRUE(hidden.device_id.empty());
  EXPECT_TRUE(hidden.label.empty());
  EXPECT_TRUE(hidden.group_id.empty());
}

TEST_F(AccountMediaDevicesTest, AggregateGroupsRetainPerDocumentPrivacySalts) {
  const auto camera =
      AccountMediaExposedDeviceInfo(Type::kMediaVideoInput, Info("camera"));
  const auto microphone =
      AccountMediaExposedDeviceInfo(Type::kMediaAudioInput, Info("microphone"));
  const auto speaker =
      AccountMediaExposedDeviceInfo(Type::kMediaAudioOutput, Info("default"));
  EXPECT_EQ(camera.group_id, microphone.group_id);
  EXPECT_EQ(camera.group_id, speaker.group_id);
  EXPECT_EQ(AccountMediaGroupHmac(Salt(), ""),
            GetHMACForRawMediaDeviceID(Salt(), camera.group_id, true));
  EXPECT_NE(AccountMediaGroupHmac(Salt("first"), "hardware"),
            AccountMediaGroupHmac(Salt("second"), "hardware"));
  EXPECT_EQ(AccountMediaDeviceHmac(Type::kMediaAudioInput, Salt("first"),
                                   "microphone"),
            AccountMediaDeviceHmac(Type::kMediaAudioInput, Salt("second"),
                                   "microphone"));
}

TEST_F(AccountMediaDevicesTest, HiddenHotplugDoesNotChangeTheExposedDeviceSet) {
  const blink::WebMediaDeviceInfoArray before = {Info("camera")};
  EXPECT_FALSE(AccountMediaAvailabilityChanged(
      Type::kMediaVideoInput, before, {Info("new-default"), Info("hidden")}));
  EXPECT_FALSE(AccountMediaAvailabilityChanged(
      Type::kMediaVideoInput, before, {Info("camera", "different label")}));
  EXPECT_TRUE(
      AccountMediaAvailabilityChanged(Type::kMediaVideoInput, before, {}));
  EXPECT_TRUE(
      AccountMediaAvailabilityChanged(Type::kMediaVideoInput, {}, before));
}

TEST_F(AccountMediaDevicesTest,
       NativeStreamParametersStayRealForTheCaptureAdapter) {
  blink::MediaStreamDevice device(
      blink::mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE, "physical-input",
      "Hardware microphone", 44100, media::ChannelLayoutConfig::Stereo(), 256);
  const auto native = device.input;
  device.matched_output_device_id = "physical-output";
  ASSERT_TRUE(AccountMediaTranslateStreamDevice(Salt(), &device));
  EXPECT_EQ(device.name, "Microphone");
  EXPECT_EQ(device.id, AccountMediaDeviceHmac(Type::kMediaAudioInput, Salt(),
                                              "physical-input"));
  EXPECT_EQ(device.group_id, AccountMediaGroupHmac(Salt(), ""));
  EXPECT_EQ(device.input.sample_rate(), native.sample_rate());
  EXPECT_EQ(device.input.channels(), native.channels());
  EXPECT_EQ(device.input.frames_per_buffer(), native.frames_per_buffer());
  EXPECT_FALSE(device.matched_output_device_id);
}

TEST_F(AccountMediaDevicesTest, DisplayCaptureDoesNotBecomeAnAccountCamera) {
  blink::MediaStreamDevice device(
      blink::mojom::MediaStreamType::DISPLAY_VIDEO_CAPTURE, "screen:0",
      "Screen");
  EXPECT_FALSE(AccountMediaTranslateStreamDevice(Salt(), &device));
  EXPECT_EQ(device.id, "screen:0");
  EXPECT_EQ(device.name, "Screen");
}

TEST_F(AccountMediaDevicesTest,
       PublicCapabilitiesDescribeTheFixedVirtualOutput) {
  auto audio = blink::mojom::AudioInputDeviceCapabilities::New();
  AccountMediaPublicAudioCapabilities(audio.get());
  EXPECT_TRUE(audio->parameters.IsValid());
  EXPECT_TRUE(audio->is_valid);
  EXPECT_EQ(audio->channels, 1);
  EXPECT_EQ(audio->sample_rate, 48000);
  EXPECT_EQ(audio->parameters.frames_per_buffer(), 480);
  EXPECT_EQ(audio->latency, audio->parameters.GetBufferDuration());
  auto video = blink::mojom::VideoInputDeviceCapabilities::New();
  video->formats.emplace_back(gfx::Size(1920, 1080), 60,
                              media::PIXEL_FORMAT_MJPEG);
  AccountMediaPublicVideoCapabilities(video.get());
  ASSERT_EQ(video->formats.size(), 1u);
  EXPECT_EQ(video->formats[0].frame_size, gfx::Size(640, 480));
  EXPECT_EQ(video->formats[0].frame_rate, 30);
  EXPECT_EQ(video->formats[0].pixel_format, media::PIXEL_FORMAT_I420);
}

}  // namespace
}  // namespace content
