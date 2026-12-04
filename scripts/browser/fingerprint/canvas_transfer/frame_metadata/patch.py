"""Carry bounded private Canvas provenance across native frame copies and Mojo."""

from pathlib import Path

HERE = Path(__file__).resolve().parent
PATHS = (
    "media/base/video_frame_metadata.h",
    "media/base/video_frame_metadata.cc",
    "media/mojo/mojom/media_types.mojom",
    "media/mojo/mojom/video_frame_metadata_mojom_traits.h",
    "media/mojo/mojom/video_frame_metadata_mojom_traits.cc",
)
ADDITIONS = {destination: HERE / name for destination, name in (
    ("media/base/account_canvas_frame_metadata_unittest.cc", "account_canvas_frame_metadata_unittest.cc"),
    ("media/mojo/mojom/account_canvas_frame_metadata_mojom_traits_unittest.cc",
     "account_canvas_frame_metadata_mojom_traits_unittest.cc"),
)}


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Missing or ambiguous private frame metadata anchor")
    return source.replace(before, after, 1)


def apply(path, source):
    if "account_canvas_origin" in source or "IsAccountCanvasOriginValid" in source:
        raise ValueError("Private Canvas frame metadata is already present")
    if path == PATHS[0]:
        source = once(source, '#include "ui/gfx/geometry/rect.h"',
                      '#include "ui/gfx/geometry/point.h"\n#include "ui/gfx/geometry/rect.h"')
        source = once(source, "// NOTE: When adding new VideoFrameMetadata fields,", """MEDIA_EXPORT bool IsAccountCanvasOriginValid(const gfx::Point& origin);
MEDIA_EXPORT std::optional<gfx::Point> OffsetAccountCanvasOrigin(
    const gfx::Point& origin, const gfx::Point& offset);

// NOTE: When adding new VideoFrameMetadata fields,""")
        return once(source, "  CaptureMetadata capture;", """  CaptureMetadata capture;

  // Private coded-pixel origin in the Canvas projection domain.
  std::optional<gfx::Point> account_canvas_origin;""")
    if path == PATHS[1]:
        source = once(source, '#include "media/base/video_frame_metadata.h"',
                      '#include "media/base/video_frame_metadata.h"\n\n#include "media/base/limits.h"')
        source = once(source, "VideoFrameMetadata::VideoFrameMetadata() = default;", """bool IsAccountCanvasOriginValid(const gfx::Point& origin) {
  constexpr int limit = limits::kMaxDimension * 2;
  return origin.x() >= -limit && origin.x() <= limit &&
         origin.y() >= -limit && origin.y() <= limit;
}

std::optional<gfx::Point> OffsetAccountCanvasOrigin(
    const gfx::Point& origin, const gfx::Point& offset) {
  if (!IsAccountCanvasOriginValid(origin) ||
      !IsAccountCanvasOriginValid(offset)) {
    return std::nullopt;
  }
  constexpr int64_t limit = int64_t{limits::kMaxDimension} * 2;
  const int64_t x = int64_t{origin.x()} + offset.x();
  const int64_t y = int64_t{origin.y()} + offset.y();
  if (x < -limit || x > limit || y < -limit || y > limit) {
    return std::nullopt;
  }
  return gfx::Point(static_cast<int>(x), static_cast<int>(y));
}

VideoFrameMetadata::VideoFrameMetadata() = default;""")
        return once(source, "  capture.MergeMetadataFrom(metadata_source.capture);",
                    "  capture.MergeMetadataFrom(metadata_source.capture);\n"
                    "  MERGE_OPTIONAL_FIELD(account_canvas_origin, metadata_source);")
    if path == PATHS[2]:
        return once(source, "  gpu.mojom.VulkanYCbCrInfo? ycbcr_info;\n};", """  gpu.mojom.VulkanYCbCrInfo? ycbcr_info;

  [MinVersion=1]
  gfx.mojom.Point? account_canvas_origin;
};""")
    if path == PATHS[3]:
        return once(source, "  static const media::CaptureMetadata& capture(", """  static const std::optional<gfx::Point>& account_canvas_origin(
      const media::VideoFrameMetadata& input) {
    return input.account_canvas_origin;
  }

  static const media::CaptureMetadata& capture(""")
    if path == PATHS[4]:
        return once(source, "  // int.\n  output->frame_sequence = input.frame_sequence();", """  std::optional<gfx::Point> account_canvas_origin;
  if (!input.ReadAccountCanvasOrigin(&account_canvas_origin) ||
      (account_canvas_origin &&
       !media::IsAccountCanvasOriginValid(*account_canvas_origin))) {
    return false;
  }
  output->account_canvas_origin = account_canvas_origin;

  // int.
  output->frame_sequence = input.frame_sequence();""")
    raise ValueError("Unknown private frame metadata target")
