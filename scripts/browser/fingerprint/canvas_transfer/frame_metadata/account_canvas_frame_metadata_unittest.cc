// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include <limits>
#include <utility>

#include "media/base/limits.h"
#include "media/base/video_frame.h"
#include "media/base/video_frame_metadata.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace media {
namespace {

TEST(AccountCanvasFrameMetadataTest, DefaultAndUnmarkedCopiesRemainUnmarked) {
  VideoFrameMetadata original;
  EXPECT_FALSE(original.account_canvas_origin);
  original.capture_counter = 17;
  VideoFrameMetadata copied(original);
  VideoFrameMetadata assigned;
  assigned = original;
  EXPECT_FALSE(copied.account_canvas_origin);
  EXPECT_FALSE(assigned.account_canvas_origin);
  EXPECT_EQ(copied.capture_counter, 17);
  EXPECT_EQ(assigned.capture_counter, 17);
}

TEST(AccountCanvasFrameMetadataTest,
     CopyMoveMergeAndTextureClearPreserveOrigin) {
  VideoFrameMetadata original;
  original.account_canvas_origin = gfx::Point(-12, 23);
  VideoFrameMetadata copied(original);
  VideoFrameMetadata moved(std::move(copied));
  VideoFrameMetadata assigned;
  assigned = moved;
  VideoFrameMetadata move_assigned;
  move_assigned = std::move(assigned);
  EXPECT_EQ(move_assigned.account_canvas_origin, gfx::Point(-12, 23));
  VideoFrameMetadata merged;
  merged.MergeMetadataFrom(move_assigned);
  merged.MergeMetadataFrom(VideoFrameMetadata());
  merged.ClearTextureFrameMetadata();
  EXPECT_EQ(merged.account_canvas_origin, gfx::Point(-12, 23));
  VideoFrameMetadata zero;
  zero.account_canvas_origin = gfx::Point();
  merged.MergeMetadataFrom(zero);
  EXPECT_EQ(merged.account_canvas_origin, gfx::Point());
}

TEST(AccountCanvasFrameMetadataTest,
     WrapKeepsCodedOriginWithoutAddingCropTwice) {
  const gfx::Size size(16, 16);
  auto frame = VideoFrame::CreateZeroInitializedFrame(
      PIXEL_FORMAT_I420, size, gfx::Rect(size), size, base::TimeDelta());
  ASSERT_TRUE(frame);
  frame->metadata().account_canvas_origin = gfx::Point(17, 23);
  auto wrapped = VideoFrame::WrapVideoFrame(
      frame, frame->format(), gfx::Rect(2, 4, 8, 6), gfx::Size(8, 6));
  ASSERT_TRUE(wrapped);
  EXPECT_EQ(wrapped->metadata().account_canvas_origin, gfx::Point(17, 23));
  EXPECT_EQ(wrapped->data(0), frame->data(0));
  EXPECT_EQ(
      OffsetAccountCanvasOrigin(*wrapped->metadata().account_canvas_origin,
                                wrapped->visible_rect().origin()),
      gfx::Point(19, 27));
  frame->metadata().account_canvas_origin.reset();
  auto control =
      VideoFrame::WrapVideoFrame(frame, frame->format(), gfx::Rect(size), size);
  ASSERT_TRUE(control);
  EXPECT_FALSE(control->metadata().account_canvas_origin);
}

TEST(AccountCanvasFrameMetadataTest,
     NegativeBoundsAndOffsetOverflowAreChecked) {
  constexpr int limit = limits::kMaxDimension * 2;
  EXPECT_TRUE(IsAccountCanvasOriginValid(gfx::Point(-limit, limit)));
  EXPECT_TRUE(IsAccountCanvasOriginValid(gfx::Point(limit, -limit)));
  EXPECT_FALSE(IsAccountCanvasOriginValid(gfx::Point(-limit - 1, 0)));
  EXPECT_FALSE(IsAccountCanvasOriginValid(gfx::Point(0, limit + 1)));
  EXPECT_EQ(OffsetAccountCanvasOrigin(gfx::Point(-8, 12), gfx::Point(3, -7)),
            gfx::Point(-5, 5));
  EXPECT_FALSE(
      OffsetAccountCanvasOrigin(gfx::Point(limit, 0), gfx::Point(1, 0)));
  EXPECT_FALSE(
      OffsetAccountCanvasOrigin(gfx::Point(0, -limit), gfx::Point(0, -1)));
  EXPECT_FALSE(OffsetAccountCanvasOrigin(
      gfx::Point(std::numeric_limits<int>::max(), 0), gfx::Point(1, 0)));
  EXPECT_FALSE(OffsetAccountCanvasOrigin(
      gfx::Point(1, 0), gfx::Point(std::numeric_limits<int>::min(), 0)));
}

}  // namespace
}  // namespace media
