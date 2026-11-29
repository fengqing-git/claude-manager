// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "media/base/audio_parameters.h"
#include "media/webrtc/account_capture_processing.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/blink/renderer/modules/mediastream/media_stream_audio_processing_layout.h"
namespace blink {
namespace {
using Effects = media::AudioParameters;
TEST(AccountAudioProcessingTest,
     TrueUsesRendererSoftwareEffectsAndNoPlatformProcessing) {
  AudioProcessingProperties properties;
  properties.echo_cancellation_mode = EchoCancellationMode::kBrowserDecides;
  properties.noise_suppression = true;
  properties.auto_gain_control = true;
  auto layout = MediaStreamAudioProcessingLayout::MakeForAccountDevice(
      properties,
      Effects::ECHO_CANCELLER | Effects::NOISE_SUPPRESSION |
          Effects::AUTOMATIC_GAIN_CONTROL,
      2);
  EXPECT_EQ(layout.platform_effects(), Effects::ACCOUNT_ISOLATED_CAPTURE);
  EXPECT_FALSE(layout.AecIsPlatformProvided());
  EXPECT_FALSE(layout.NeedApmInAudioService());
  EXPECT_TRUE(layout.NeedWebrtcAudioProcessing());
  EXPECT_EQ(layout.properties().echo_cancellation_mode,
            EchoCancellationMode::kBrowserDecides);
  const auto& settings = layout.webrtc_processing_settings();
  EXPECT_TRUE(settings.echo_cancellation);
  EXPECT_TRUE(settings.noise_suppression);
  EXPECT_TRUE(settings.automatic_gain_control);
  EXPECT_TRUE(settings.multi_channel_capture_processing);
  EXPECT_FALSE(settings.use_loopback_aec_reference);
}
TEST(AccountAudioProcessingTest,
     FalseKeepsRealUnprocessedSignalWithoutGlobalControls) {
  auto properties = AudioProcessingProperties::Disabled();
  auto layout = MediaStreamAudioProcessingLayout::MakeForAccountDevice(
      properties, Effects::ECHO_CANCELLER | Effects::NOISE_SUPPRESSION, 1);
  EXPECT_EQ(layout.platform_effects(), Effects::ACCOUNT_ISOLATED_CAPTURE);
  EXPECT_FALSE(layout.NeedWebrtcAudioProcessing());
  EXPECT_FALSE(layout.NeedApmInAudioService());
  EXPECT_FALSE(layout.AecIsPlatformProvided());
  EXPECT_FALSE(layout.webrtc_processing_settings().echo_cancellation);
  EXPECT_FALSE(layout.webrtc_processing_settings().noise_suppression);
  EXPECT_FALSE(layout.webrtc_processing_settings().automatic_gain_control);
}
TEST(AccountAudioProcessingTest,
     RemoteOnlyUsesPeerReferenceAndPreservesRequestedMode) {
  auto properties = AudioProcessingProperties::Disabled();
  properties.echo_cancellation_mode = EchoCancellationMode::kRemoteOnly;
  auto layout = MediaStreamAudioProcessingLayout::MakeForAccountDevice(
      properties, Effects::ECHO_CANCELLER, 1);
  EXPECT_EQ(layout.properties().echo_cancellation_mode,
            EchoCancellationMode::kRemoteOnly);
  EXPECT_TRUE(layout.webrtc_processing_settings().echo_cancellation);
  EXPECT_FALSE(layout.webrtc_processing_settings().use_loopback_aec_reference);
  EXPECT_FALSE(layout.AecIsPlatformProvided());
  EXPECT_FALSE(layout.NeedApmInAudioService());
  EXPECT_EQ(layout.platform_effects(), Effects::ACCOUNT_ISOLATED_CAPTURE);
}
TEST(AccountAudioProcessingTest,
     ManagedAgcRetainsDigitalProcessingWithoutHardwareVolume) {
  media::AudioParameters input(media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
                               media::ChannelLayoutConfig::Mono(), 48000, 480);
  input.set_effects(Effects::ACCOUNT_ISOLATED_CAPTURE);
  webrtc::AudioProcessing::Config config;
  config.gain_controller1.enabled = true;
  config.gain_controller1.analog_gain_controller.enabled = true;
  config.gain_controller2.enabled = true;
  config.gain_controller2.adaptive_digital.enabled = true;
  config.gain_controller2.input_volume_controller.enabled = true;
  media::ConfigureAccountCaptureProcessing(input, config);
  EXPECT_FALSE(config.gain_controller1.enabled);
  EXPECT_FALSE(config.gain_controller1.analog_gain_controller.enabled);
  EXPECT_FALSE(config.gain_controller2.input_volume_controller.enabled);
  EXPECT_TRUE(config.gain_controller2.enabled);
  EXPECT_TRUE(config.gain_controller2.adaptive_digital.enabled);
}
TEST(AccountAudioProcessingTest, UnmanagedAgcConfigurationRemainsUnchanged) {
  media::AudioParameters input(media::AudioParameters::AUDIO_PCM_LOW_LATENCY,
                               media::ChannelLayoutConfig::Mono(), 48000, 480);
  webrtc::AudioProcessing::Config config;
  config.gain_controller1.enabled = true;
  config.gain_controller1.analog_gain_controller.enabled = true;
  config.gain_controller2.input_volume_controller.enabled = true;
  media::ConfigureAccountCaptureProcessing(input, config);
  EXPECT_TRUE(config.gain_controller1.enabled);
  EXPECT_TRUE(config.gain_controller1.analog_gain_controller.enabled);
  EXPECT_TRUE(config.gain_controller2.input_volume_controller.enabled);
}
}  // namespace
}  // namespace blink
