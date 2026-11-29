// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include <array>
#include <limits>

#include "media/base/limits.h"
#include "media/mojo/mojom/media_types.mojom.h"
#include "media/mojo/mojom/video_frame_metadata_mojom_traits.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace media {
namespace {

bool RoundTrip(VideoFrameMetadata input, VideoFrameMetadata* output) {
  const auto wire = mojom::VideoFrameMetadata::Serialize(&input);
  return mojom::VideoFrameMetadata::Deserialize(wire.data(), wire.size(),
                                                output);
}

TEST(AccountCanvasFrameMetadataMojomTest, UnmarkedAndSignedOriginsRoundTrip) {
  VideoFrameMetadata input;
  input.capture_counter = 23;
  input.frame_duration = base::Milliseconds(10);
  VideoFrameMetadata output;
  ASSERT_TRUE(RoundTrip(input, &output));
  EXPECT_FALSE(output.account_canvas_origin);
  EXPECT_EQ(output.capture_counter, 23);
  EXPECT_EQ(output.frame_duration, base::Milliseconds(10));
  constexpr int limit = limits::kMaxDimension * 2;
  for (const gfx::Point origin :
       {gfx::Point(), gfx::Point(-7, 19), gfx::Point(-limit, limit)}) {
    input.account_canvas_origin = origin;
    ASSERT_TRUE(RoundTrip(input, &output));
    EXPECT_EQ(output.account_canvas_origin, origin);
    EXPECT_EQ(output.capture_counter, 23);
  }
}

TEST(AccountCanvasFrameMetadataMojomTest, OutOfRangeAndOverflowOriginsReject) {
  constexpr int limit = limits::kMaxDimension * 2;
  for (const gfx::Point origin :
       {gfx::Point(-limit - 1, 0), gfx::Point(0, limit + 1),
        gfx::Point(std::numeric_limits<int>::min(), 0),
        gfx::Point(0, std::numeric_limits<int>::max())}) {
    VideoFrameMetadata input;
    input.account_canvas_origin = origin;
    VideoFrameMetadata output;
    EXPECT_FALSE(RoundTrip(input, &output));
  }
}

TEST(AccountCanvasFrameMetadataMojomTest, MalformedAndTruncatedWireReject) {
  VideoFrameMetadata input;
  input.account_canvas_origin = gfx::Point(13, -19);
  auto wire = mojom::VideoFrameMetadata::Serialize(&input);
  ASSERT_GT(wire.size(), 8u);
  for (const size_t size : std::array<size_t, 4>{0, 1, 7, wire.size() - 1}) {
    VideoFrameMetadata output;
    EXPECT_FALSE(
        mojom::VideoFrameMetadata::Deserialize(wire.data(), size, &output));
  }
  wire[0] = 0;
  wire[1] = 0;
  wire[2] = 0;
  wire[3] = 0;
  VideoFrameMetadata output;
  EXPECT_FALSE(mojom::VideoFrameMetadata::Deserialize(wire.data(), wire.size(),
                                                      &output));
}

}  // namespace
}  // namespace media
