// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/mediastream/account_camera_capture.h"

#include <algorithm>
#include <vector>

#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "media/gfx/paint_canvas_video_renderer.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/skia/include/core/SkColor.h"
#include "third_party/skia/include/core/SkPixmap.h"
namespace blink {
namespace {
scoped_refptr<media::VideoFrame> Camera(
    const gfx::ColorSpace& space,
    const gfx::Size& size = gfx::Size(1280, 720)) {
  auto frame = media::VideoFrame::CreateFrame(
      media::PIXEL_FORMAT_ABGR, size, gfx::Rect(size), size, base::Seconds(3));
  for (int row = 0; row < size.height(); ++row) {
    auto pixels = frame->writable_span(0).subspan(
        static_cast<size_t>(row * frame->stride(0)),
        static_cast<size_t>(size.width() * 4));
    for (size_t index = 0; index < pixels.size(); index += 4) {
      pixels[index] = 128;
      pixels[index + 1] = 128;
      pixels[index + 2] = 128;
      pixels[index + 3] = 255;
    }
  }
  frame->set_color_space(space);
  frame->metadata().capture_begin_time = base::TimeTicks::Now();
  frame->metadata().capture_end_time = base::TimeTicks::Now();
  frame->metadata().capture.source_size = size;
  frame->metadata().device_scale_factor = 2;
  return frame;
}
TEST(AccountCameraCaptureTest,
     MaterializesFixedPixelsAndConvertsActualHdrToStandardSdr) {
  media::VideoFramePool pool;
  media::VideoFrameConverter converter;
  auto standard = AccountCameraCapture::Convert(
      Camera(gfx::ColorSpace::CreateSRGB()), pool, converter);
  auto hdr = AccountCameraCapture::Convert(
      Camera(gfx::ColorSpace::CreateHDR10()), pool, converter);
  ASSERT_TRUE(standard);
  ASSERT_TRUE(hdr);
  const gfx::ColorSpace expected(
      gfx::ColorSpace::PrimaryID::BT709, gfx::ColorSpace::TransferID::SRGB,
      gfx::ColorSpace::MatrixID::BT709, gfx::ColorSpace::RangeID::FULL);
  for (const auto& frame : {standard, hdr}) {
    EXPECT_EQ(frame->coded_size(), gfx::Size(640, 480));
    EXPECT_EQ(frame->natural_size(), gfx::Size(640, 480));
    EXPECT_EQ(frame->format(), media::PIXEL_FORMAT_I420);
    EXPECT_EQ(frame->ColorSpace(), expected);
    EXPECT_FALSE(frame->ColorSpace().IsHDR());
    EXPECT_FALSE(frame->metadata().capture.source_size.has_value());
    EXPECT_FALSE(frame->metadata().capture_begin_time.has_value());
    EXPECT_FALSE(frame->metadata().capture_end_time.has_value());
    EXPECT_FALSE(frame->metadata().device_scale_factor.has_value());
  }
  EXPECT_GT(
      std::abs(int{hdr->data_span(0)[100]} - int{standard->data_span(0)[100]}),
      10);
}
TEST(AccountCameraCaptureTest,
     RotationAndMirroringAreMaterializedBeforeMetadataRemoval) {
  media::VideoFramePool pool;
  media::VideoFrameConverter converter;
  auto frame = Camera(gfx::ColorSpace::CreateREC709());
  for (int y = 0; y < 720; ++y) {
    auto row = frame->writable_span(0).subspan(
        static_cast<size_t>(y) * frame->stride(0), 1280u * 4);
    for (size_t x = 0; x < 1280; ++x) {
      row[x * 4] = (x < 640 && y < 360) || (x >= 640 && y >= 360) ? 255 : 0;
      row[x * 4 + 1] = x >= 640 ? 255 : 0;
      row[x * 4 + 2] = y >= 360 ? 255 : 0;
    }
  }
  frame->metadata().transformation =
      media::VideoTransformation(media::VIDEO_ROTATION_90, true);
  auto adapted = AccountCameraCapture::Convert(frame, pool, converter);
  ASSERT_TRUE(adapted);
  EXPECT_EQ(adapted->coded_size(), gfx::Size(640, 480));
  EXPECT_FALSE(adapted->metadata().transformation.has_value());
  std::vector<uint8_t> pixels(640 * 480 * 4);
  media::PaintCanvasVideoRenderer::ConvertVideoFrameToRGBPixels(
      adapted.get(), pixels, 640 * 4);
  SkPixmap image(SkImageInfo::MakeN32Premul(640, 480), pixels.data(), 640 * 4);
  const auto top_left = image.getColor(160, 120),
             top_right = image.getColor(480, 120),
             bottom_left = image.getColor(160, 360);
  EXPECT_GT(SkColorGetR(top_left), 200u);
  EXPECT_LT(SkColorGetB(top_left), 50u);
  EXPECT_GT(SkColorGetB(top_right), 200u);
  EXPECT_LT(SkColorGetR(top_right), 50u);
  EXPECT_GT(SkColorGetG(bottom_left), 200u);
  EXPECT_LT(SkColorGetB(bottom_left), 50u);
}
TEST(AccountCameraCaptureTest,
     SmallerNativeFramesAreActuallyUpscaledToTheLogicalDevice) {
  media::VideoFramePool pool;
  media::VideoFrameConverter converter;
  auto adapted = AccountCameraCapture::Convert(
      Camera(gfx::ColorSpace::CreateSRGB(), gfx::Size(320, 240)), pool,
      converter);
  ASSERT_TRUE(adapted);
  EXPECT_EQ(adapted->coded_size(), gfx::Size(640, 480));
  EXPECT_EQ(adapted->visible_rect(), gfx::Rect(640, 480));
}
TEST(AccountCameraCaptureTest,
     RealFrameIsResampledAtFixedCadenceAndStopsWithTheAdapter) {
  base::test::TaskEnvironment tasks(
      base::test::TaskEnvironment::TimeSource::MOCK_TIME);
  std::vector<base::TimeDelta> timestamps;
  {
    AccountCameraCapture camera(base::BindLambdaForTesting(
        [&](scoped_refptr<media::VideoFrame> frame, base::TimeTicks) {
          timestamps.push_back(frame->timestamp());
          EXPECT_EQ(frame->coded_size(), gfx::Size(640, 480));
        }));
    ASSERT_TRUE(camera.Push(Camera(gfx::ColorSpace::CreateSRGB())));
    tasks.FastForwardBy(base::Milliseconds(105));
    ASSERT_EQ(timestamps.size(), 4u);
    EXPECT_EQ(timestamps[0], base::Seconds(3));
    EXPECT_EQ(timestamps[1], base::Seconds(3) + base::Microseconds(33333));
    EXPECT_EQ(timestamps[2], base::Seconds(3) + base::Microseconds(66666));
    EXPECT_EQ(timestamps[3], base::Seconds(3) + base::Microseconds(100000));
  }
  const auto count = timestamps.size();
  tasks.FastForwardBy(base::Seconds(1));
  EXPECT_EQ(timestamps.size(), count);
}
TEST(AccountCameraCaptureTest,
     NativeNv12PlanesAreMaterializedAndCarryNoPhysicalMetadata) {
  const gfx::Size size(1280, 720);
  auto frame = media::VideoFrame::CreateFrame(
      media::PIXEL_FORMAT_NV12, size, gfx::Rect(size), size, base::Seconds(3));
  ASSERT_TRUE(frame);
  std::ranges::fill(frame->writable_span(0), 100);
  std::ranges::fill(frame->writable_span(1), 128);
  frame->set_color_space(gfx::ColorSpace::CreateREC709());
  frame->metadata().capture_begin_time = base::TimeTicks::Now();
  frame->metadata().capture.source_size = size;
  media::VideoFramePool pool;
  media::VideoFrameConverter converter;
  auto output = AccountCameraCapture::Convert(frame, pool, converter);
  ASSERT_TRUE(output);
  EXPECT_EQ(output->format(), media::PIXEL_FORMAT_I420);
  EXPECT_EQ(output->coded_size(), gfx::Size(640, 480));
  EXPECT_FALSE(output->metadata().capture.source_size.has_value());
  EXPECT_FALSE(output->metadata().capture_begin_time.has_value());
  EXPECT_GT(output->data_span(0)[100], 70);
  EXPECT_LT(output->data_span(0)[100], 130);
}
TEST(AccountCameraCaptureTest, MissingFrameDoesNotStartAReplayTimer) {
  base::test::TaskEnvironment tasks(
      base::test::TaskEnvironment::TimeSource::MOCK_TIME);
  int count = 0;
  AccountCameraCapture camera(base::BindLambdaForTesting(
      [&](scoped_refptr<media::VideoFrame>, base::TimeTicks) { ++count; }));
  EXPECT_FALSE(camera.Push(nullptr));
  tasks.FastForwardBy(base::Seconds(3));
  EXPECT_EQ(count, 0);
}
}  // namespace
}  // namespace blink
