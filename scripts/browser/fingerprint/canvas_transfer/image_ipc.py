"""Use a private typed payload for tagged images without truncating HDR to N32."""
from ..media.renderer.edits import include, once
M = "third_party/blink/public/mojom/messaging/static_bitmap_image.mojom"
C = "third_party/blink/renderer/core/messaging/blink_transferable_message_mojom_traits.cc"
PATHS = (M, C)


def apply(path, source):
    if path == M:
        source = once(source, 'import "skia/public/mojom/bitmap.mojom";', 'import "skia/public/mojom/bitmap.mojom";\nimport "mojo/public/mojom/base/big_buffer.mojom";\nimport "ui/gfx/geometry/mojom/geometry.mojom";\nimport "ui/gfx/mojom/hdr_metadata.mojom";')
        source = once(source, "union SerializedStaticBitmapImage {", '''struct AccountCanvasBitmap {
  uint32 width;
  uint32 height;
  uint32 color_type;
  uint32 alpha_type;
  array<uint8> color_space;
  mojo_base.mojom.BigBuffer pixel_data;
  gfx.mojom.Point origin;
  uint32 orientation;
  gfx.mojom.HDRMetadata hdr_metadata;
};

union SerializedStaticBitmapImage {''')
        return once(source, "  AcceleratedStaticBitmapImage accelerated_image;", "  AcceleratedStaticBitmapImage accelerated_image;\n  AccountCanvasBitmap account_canvas_bitmap;")
    if path == C:
        source = include(source, C.replace(".cc", ".h"), "third_party/blink/renderer/core/messaging/account_canvas_bitmap_ipc.h")
        source = once(source, "  for (auto& bitmap_contents : input.message->GetImageBitmapContentsArray()) {", '''  for (auto& bitmap_contents : input.message->GetImageBitmapContentsArray()) {
    if (bitmap_contents->AccountCanvasOrigin()) {
      auto serialized = blink::SerializeAccountCanvasBitmap(bitmap_contents);
      if (!serialized) return {};
      out.push_back(std::move(serialized));
      continue;
    }''')
        return once(source, "  for (auto& image : images) {\n    if (image->is_bitmap()) {", '''  for (auto& image : images) {
    if (image->is_account_canvas_bitmap()) {
      auto bitmap = blink::DeserializeAccountCanvasBitmap(*image->get_account_canvas_bitmap());
      if (!bitmap) return false;
      image_bitmap_contents_array.push_back(std::move(bitmap));
    } else if (image->is_bitmap()) {''')
    raise ValueError("Unknown Canvas bitmap IPC target")
