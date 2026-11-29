// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/mediastream/account_capture_constraints.h"

#include "testing/gtest/include/gtest/gtest.h"
namespace blink {
namespace {
MediaConstraints Input(MediaTrackConstraintSetPlatform basic,
                       Vector<MediaTrackConstraintSetPlatform> advanced = {}) {
  MediaConstraints value;
  value.Initialize(basic, advanced);
  return value;
}
TEST(AccountCaptureConstraintsTest,
     ValidatesLogicalDimensionsWithoutChangingDeviceSelection) {
  MediaTrackConstraintSetPlatform basic;
  basic.width.SetExact(640);
  basic.height.SetExact(480);
  basic.frame_rate.SetExact(30);
  basic.device_id.SetExact("virtual-origin-salted-id");
  auto result = NormalizeAccountCaptureConstraints(Input(basic), true);
  ASSERT_EQ(result.failed, nullptr);
  EXPECT_TRUE(result.constraints.Basic().width.IsUnconstrained());
  EXPECT_TRUE(result.constraints.Basic().frame_rate.IsUnconstrained());
  EXPECT_TRUE(
      result.constraints.Basic().device_id.Matches("virtual-origin-salted-id"));
  EXPECT_FALSE(result.constraints.Basic().device_id.Matches("physical-id"));
  basic.width.SetExact(1280);
  EXPECT_STREQ(NormalizeAccountCaptureConstraints(Input(basic), true).failed,
               "width");
}
TEST(AccountCaptureConstraintsTest,
     IncompatibleAdvancedGroupsAreSkippedAsWholeGroups) {
  MediaTrackConstraintSetPlatform wrong, valid;
  wrong.width.SetExact(1280);
  wrong.device_id.SetExact("wrong");
  valid.width.SetExact(640);
  valid.device_id.SetExact("right");
  auto result =
      NormalizeAccountCaptureConstraints(Input({}, {wrong, valid}), true);
  ASSERT_EQ(result.failed, nullptr);
  ASSERT_EQ(result.constraints.Advanced().size(), 1u);
  EXPECT_TRUE(result.constraints.Advanced()[0].device_id.Matches("right"));
}
TEST(AccountCaptureConstraintsTest,
     SampleRateChannelsLatencyAndUnsupportedControlsHaveRealLimits) {
  MediaTrackConstraintSetPlatform basic;
  basic.sample_rate.SetExact(48000);
  basic.channel_count.SetExact(1);
  basic.latency.SetExact(0.01);
  auto result = NormalizeAccountCaptureConstraints(Input(basic), false);
  ASSERT_EQ(result.failed, nullptr);
  EXPECT_TRUE(result.constraints.Basic().sample_rate.IsUnconstrained());
  basic.sample_rate.SetExact(44100);
  EXPECT_STREQ(NormalizeAccountCaptureConstraints(Input(basic), false).failed,
               "sampleRate");
  basic = {};
  basic.pan.SetExactBoolean(true);
  EXPECT_STREQ(NormalizeAccountCaptureConstraints(Input(basic), true).failed,
               "pan");
  basic = {};
  basic.resize_mode.SetExact("none");
  EXPECT_STREQ(NormalizeAccountCaptureConstraints(Input(basic), true).failed,
               "resizeMode");
}
TEST(AccountCaptureConstraintsTest,
     UnsupportedSystemWideEchoCannotProbePhysicalCapabilities) {
  MediaTrackConstraintSetPlatform basic;
  basic.echo_cancellation.SetExactString("all");
  EXPECT_STREQ(NormalizeAccountCaptureConstraints(Input(basic), false).failed,
               "echoCancellation");
  MediaTrackConstraintSetPlatform ideal;
  ideal.echo_cancellation.SetIdealString("all");
  ideal.echo_cancellation.SetExactBoolean(true);
  auto result =
      NormalizeAccountCaptureConstraints(Input(ideal, {basic}), false);
  ASSERT_EQ(result.failed, nullptr);
  EXPECT_FALSE(result.constraints.Basic().echo_cancellation.HasIdealString());
  EXPECT_TRUE(result.constraints.Basic().echo_cancellation.ExactBoolean());
  EXPECT_TRUE(result.constraints.Advanced().empty());
  ideal.echo_cancellation.ResetToUnconstrained();
  ideal.echo_cancellation.SetExactString("remote-only");
  result = NormalizeAccountCaptureConstraints(Input(ideal), false);
  ASSERT_EQ(result.failed, nullptr);
  EXPECT_EQ(result.constraints.Basic().echo_cancellation.ExactString(),
            "remote-only");
  for (const auto mode : AccountAudioEchoCapabilities()) {
    EXPECT_NE(mode, EchoCancellationMode::kAll);
  }
}
TEST(AccountCaptureConstraintsTest,
     SourceSelectionRemainsNativeForTheSeparateLogicalOutputStage) {
  media::VideoCaptureParams params;
  params.requested_format = media::VideoCaptureFormat(gfx::Size(320, 240), 15,
                                                      media::PIXEL_FORMAT_I420);
  VideoCaptureSettings native("virtual", params, std::nullopt,
                              VideoTrackAdapterSettings(), std::nullopt,
                              std::nullopt);
  auto fixed = AccountVideoCaptureSettings(native);
  EXPECT_EQ(fixed.Format(), params.requested_format);
  EXPECT_EQ(fixed.track_adapter_settings(), native.track_adapter_settings());
}
}  // namespace
}  // namespace blink
