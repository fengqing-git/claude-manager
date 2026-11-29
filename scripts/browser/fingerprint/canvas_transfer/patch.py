"""Protect native Canvas export boundaries while retaining native video sources."""
from pathlib import Path
from ..media.renderer.edits import include, once, within
from . import bitmap_lineage, frame_readback, image_serialization, image_ipc
from .frame_metadata import patch as frame_metadata
HERE = Path(__file__).resolve().parent
PLATFORM = "third_party/blink/renderer/platform/graphics/"
CORE = "third_party/blink/renderer/core/"
WEB = "third_party/blink/renderer/modules/webcodecs/video_frame.cc"
IMAGE = CORE + "imagebitmap/image_bitmap.cc"
OFFSCREEN = CORE + "offscreencanvas/offscreen_canvas.cc"
HTML = CORE + "html/canvas/html_canvas_element.cc"
EXPORT_PATHS = (WEB, IMAGE, OFFSCREEN, HTML)
ADDITIONS = {PLATFORM + name: HERE / name for name in (
    "account_canvas_transfer.h", "account_canvas_transfer.cc", "account_canvas_transfer_test.cc")}
HEADER = PLATFORM + "account_canvas_transfer.h"


def export(path, source):
    if path not in EXPORT_PATHS: raise ValueError("Unknown Canvas transfer target")
    own = path.replace(".cc", ".h")
    source = include(source, own, HEADER)
    if path == WEB:
        return once(source, "  const auto paint_image = image->PaintImageForCurrentFrame();", """  if (image_source->IsCanvasElement() || image_source->IsOffscreenCanvas()) {
    auto exported = AccountCanvasExportSnapshot(To<StaticBitmapImage>(image.get()));
    if (!exported) {
      exception_state.ThrowDOMException(DOMExceptionCode::kOperationError,
                                        "Canvas export failed");
      return nullptr;
    }
    image = std::move(exported);
  }
  const auto paint_image = image->PaintImageForCurrentFrame();""")
    if path == IMAGE:
        def constructor(body):
            return once(body, "  const ParsedOptions parsed_options = ParseOptions(options, crop_rect, input);", """  input = AccountCanvasExportSnapshot(std::move(input));
  if (!input) return;
  const ParsedOptions parsed_options = ParseOptions(options, crop_rect, input);""")
        source = within(source, "ImageBitmap::ImageBitmap(HTMLCanvasElement* canvas,", "ImageBitmap::ImageBitmap(OffscreenCanvas* offscreen_canvas,", constructor)
        return within(source, "ImageBitmap::ImageBitmap(OffscreenCanvas* offscreen_canvas,", "ImageBitmap::ImageBitmap(const SkPixmap& pixmap,", constructor)
    if path == OFFSCREEN:
        def transfer(body):
            return once(body, "  return image;", """  if (image) {
    auto snapshot = AccountCanvasExportSnapshot(image->BitmapImage());
    if (!snapshot) {
      image->close();
      exception_state.ThrowDOMException(DOMExceptionCode::kOperationError,
                                        "Canvas export failed");
      return nullptr;
    }
    if (snapshot == image->BitmapImage()) return image;
    auto* exported = MakeGarbageCollected<ImageBitmap>(std::move(snapshot));
    image->close();
    return exported;
  }
  return image;""")
        return within(source, "ImageBitmap* OffscreenCanvas::transferToImageBitmap(", "scoped_refptr<Image> OffscreenCanvas::GetSourceImageForCanvas(", transfer)
    if path == HTML:
        source = include(source, own, "third_party/blink/renderer/platform/account_fingerprint.h")
        def capture(body):
            body = once(body, "  const bool context_color_is_opaque = IsOpaque();",
                        "  const auto* account_fingerprint = CurrentAccountFingerprint();\n"
                        "  const bool account_canvas_projection = account_fingerprint &&\n"
                        "      !account_fingerprint->UsesNativeReadbacks();\n"
                        "  const bool context_color_is_opaque = IsOpaque();")
            body = once(body, "    if (context_ && (context_color_is_opaque || can_discard_alpha) &&", """    if (!account_canvas_projection && context_ && (context_color_is_opaque || can_discard_alpha) &&""")
            return once(body, """      if (status != kNormalSourceImageStatus)
        continue;
    }""", """      if (status != kNormalSourceImageStatus)
        continue;
      source_image = AccountCanvasExportSnapshot(std::move(source_image));
      if (!source_image) continue;
    }""")
        return within(source, "void HTMLCanvasElement::NotifyListenersCanvasChanged() {", "// Returns an image and the image's resolution scale factor.", capture)
    raise ValueError("Unknown Canvas transfer target")

ADDITIONS.update({"third_party/blink/renderer/modules/webcodecs/" + name: HERE / name for name in (
    "account_canvas_video_readback.h", "account_canvas_video_readback.cc")})
ADDITIONS.update({"third_party/blink/renderer/core/messaging/" + name: HERE / name for name in (
    "account_canvas_bitmap_ipc.h", "account_canvas_bitmap_ipc.cc", "account_canvas_bitmap_ipc_test.cc")})
ADDITIONS.update(frame_metadata.ADDITIONS)
PATHS = tuple(dict.fromkeys((*EXPORT_PATHS, *bitmap_lineage.PATHS, *frame_readback.PATHS, *frame_metadata.PATHS, *image_serialization.PATHS, *image_ipc.PATHS)))

def apply(path, source):
    if path not in PATHS: raise ValueError("Unknown Canvas provenance target")
    if path in EXPORT_PATHS: source = export(path, source)
    for recipe in (frame_metadata, bitmap_lineage, frame_readback, image_serialization, image_ipc):
        if path in recipe.PATHS: source = recipe.apply(path, source)
    return source
