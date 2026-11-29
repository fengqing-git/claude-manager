"""Retain bounded Canvas provenance in ImageBitmap structured clones."""
from ..media.renderer.edits import include, once, within
D = "third_party/blink/renderer/bindings/core/v8/serialization/"
PATHS = (D + "serialized_params.h", D + "v8_script_value_serializer.cc", D + "v8_script_value_deserializer.cc")


def apply(path, source):
    if path == PATHS[0]:
        return once(source, "  kLast = kImageOrientationTag,", "  kAccountCanvasOriginTag = 9,\n  kLast = kAccountCanvasOriginTag,")
    own = path.replace(".cc", ".h")
    source = include(source, own, "media/base/video_frame_metadata.h")
    source = include(source, own, "media/base/limits.h")
    if path == PATHS[1]:
        def bitmap(body):
            return once(body, "    WriteUint32Enum(ImageSerializationTag::kEndTag);", '''    if (auto origin = image_bitmap->BitmapImage()->AccountCanvasOrigin()) {
      if (!media::IsAccountCanvasOriginValid(*origin)) {
        exception_state.ThrowDOMException(DOMExceptionCode::kDataCloneError, "Invalid Canvas origin");
        return false;
      }
      WriteUint32Enum(ImageSerializationTag::kAccountCanvasOriginTag);
      constexpr int limit = media::limits::kMaxDimension * 2;
      WriteUint32(static_cast<uint32_t>(origin->x() + limit));
      WriteUint32(static_cast<uint32_t>(origin->y() + limit));
    }
    WriteUint32Enum(ImageSerializationTag::kEndTag);''')
        return within(source, "  if (auto* image_bitmap = dispatcher.ToMostDerived<ImageBitmap>()) {", "  if (auto* image_data = dispatcher.ToMostDerived<ImageData>()) {", bitmap)
    if path == PATHS[2]:
        def bitmap(body):
            body = once(body, "      const void* pixels = nullptr;", "      const void* pixels = nullptr;\n      std::optional<gfx::Point> account_canvas_origin;")
            body = once(body, "            case ImageSerializationTag::kEndTag:", '''            case ImageSerializationTag::kAccountCanvasOriginTag: {
              uint32_t x, y;
              constexpr uint32_t limit = media::limits::kMaxDimension * 2;
              if (account_canvas_origin || !ReadUint32(&x) || !ReadUint32(&y) || x > limit * 2 || y > limit * 2) return nullptr;
              account_canvas_origin = gfx::Point(static_cast<int>(x) - static_cast<int>(limit), static_cast<int>(y) - static_cast<int>(limit));
              if (!media::IsAccountCanvasOriginValid(*account_canvas_origin)) return nullptr;
              break;
            }
            case ImageSerializationTag::kEndTag:''')
            return once(body, '''      return MakeGarbageCollected<ImageBitmap>(pixmap, origin_clean,
                                               settings.GetImageOrientation());''', '''      auto* bitmap = MakeGarbageCollected<ImageBitmap>(pixmap, origin_clean, settings.GetImageOrientation());
      if (!bitmap->BitmapImage()) return nullptr;
      bitmap->BitmapImage()->SetAccountCanvasOrigin(account_canvas_origin);
      return bitmap;''')
        source = within(source, "    case kImageBitmapTag: {", "    case kImageBitmapTransferTag: {", bitmap)
        return within(source, "    case kImageDataTag: {", "    case kDOMPointTag: {",
            lambda body: once(body, "            case ImageSerializationTag::kImageOrientationTag:",
                "            case ImageSerializationTag::kImageOrientationTag:\n            case ImageSerializationTag::kAccountCanvasOriginTag:"))
    raise ValueError("Unknown Canvas clone target")
