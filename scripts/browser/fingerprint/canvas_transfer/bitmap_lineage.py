"""Keep private Canvas provenance on immutable image copies and transforms."""
from ..media.renderer.edits import include, once
P = "third_party/blink/renderer/platform/graphics/"
PATHS = (P + "static_bitmap_image.h", P + "static_bitmap_image_transform.cc", P + "accelerated_static_bitmap_image.cc")


def apply(path, source):
    if path == PATHS[0]:
        source = once(source, '#include "base/byte_size.h"', '#include <optional>\n#include "base/byte_size.h"\n#include "ui/gfx/geometry/point.h"')
        source = once(source, '  bool OriginClean() const { return is_origin_clean_; }', '''  std::optional<gfx::Point> AccountCanvasOrigin() const { return account_canvas_origin_; }
  void SetAccountCanvasOrigin(std::optional<gfx::Point> origin) { account_canvas_origin_ = origin; }
  bool OriginClean() const { return is_origin_clean_; }''')
        return once(source, '  bool is_origin_clean_ = true;', '  bool is_origin_clean_ = true;\n  std::optional<gfx::Point> account_canvas_origin_;')
    if path == PATHS[1]:
        source = include(source, P + "static_bitmap_image_transform.h", "media/base/video_frame_metadata.h")
        return once(source, '''  if (!options.premultiply_alpha) {
    return ApplyUsingPixmap(source, options);
  }
  return ApplyWithBlit(source, options);''', '''  if (!options.premultiply_alpha) {
    result = ApplyUsingPixmap(source, options);
  } else {
    result = ApplyWithBlit(source, options);
  }
  if (result && source->AccountCanvasOrigin()) {
    std::optional<gfx::Point> origin;
    if (!options.flip_y && options.source_rect.size() == options.dest_size &&
        source->Orientation().Orientation() == ImageOrientationEnum::kDefault) {
      origin = media::OffsetAccountCanvasOrigin(*source->AccountCanvasOrigin(), options.source_rect.origin());
    }
    result->SetAccountCanvasOrigin(origin.value_or(gfx::Point()));
  }
  return result;''')
    if path == PATHS[2]:
        return once(source, """  return UnacceleratedStaticBitmapImage::Create(
      PaintImageForCurrentFrame().GetSwSkImage(), orientation_, hdr_metadata_);""", """  if (AccountCanvasOrigin()) {
    auto image = UnacceleratedStaticBitmapImage::Create(
        PaintImageForCurrentFrame().GetSwSkImage(), orientation_, GetHdrMetadata());
    if (image) {
      image->SetAccountCanvasOrigin(AccountCanvasOrigin());
      image->SetOriginClean(OriginClean());
    }
    return image;
  }
  return UnacceleratedStaticBitmapImage::Create(
      PaintImageForCurrentFrame().GetSwSkImage(), orientation_, hdr_metadata_);""")
    raise ValueError("Unknown immutable Canvas lineage target")
