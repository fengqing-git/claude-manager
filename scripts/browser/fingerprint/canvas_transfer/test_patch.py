"""Source contracts for native Canvas exporters; no browser or user data."""
from pathlib import Path
import unittest
from . import patch
from .baseline import recorded_overlay

class CanvasTransferRecipeTests(unittest.TestCase):
    def changed(self, name): return recorded_overlay()[1][name]

    def test_all_native_exports_are_transformed_and_own_sources_are_modular(self):
        before, after = recorded_overlay()
        for name in patch.PATHS: self.assertNotEqual(before[name], after[name])
        for path in patch.ADDITIONS.values():
            self.assertTrue(path.is_file())
            self.assertLessEqual(len(path.read_text().splitlines()), 400)

    def test_origin_and_constructor_validation_precede_owned_copy(self):
        source = self.changed(patch.WEB)
        copy = source.index("AccountCanvasExportSnapshot(To<StaticBitmapImage>(image.get()))")
        self.assertLess(source.index("image_source->WouldTaintOrigin()"), copy)
        self.assertLess(source.index("VideoFrameInit must provide timestamp"), copy)
        self.assertIn("image_source->IsCanvasElement() || image_source->IsOffscreenCanvas()", source)

    def test_user_buffers_native_video_and_camera_paths_are_byte_for_byte_unchanged(self):
        original, _ = recorded_overlay()
        before = original[patch.WEB]
        after = self.changed(patch.WEB)
        start = "VideoFrame* VideoFrame::Create(ScriptState* script_state,\n                               const AllowSharedBufferSource* data,"
        end = "uint32_t VideoFrame::codedWidth() const {"
        self.assertEqual(before[before.index(start):before.index(end)], after[after.index(start):after.index(end)])
        start = "  // Special case <video> and VideoFrame to directly use the underlying frame."
        end = "  // Some elements like OffscreenCanvas won't choose a default size"
        self.assertEqual(before[before.index(start):before.index(end)], after[after.index(start):after.index(end)])

    def test_image_bitmap_copy_does_not_modify_imagedata_or_video_constructors(self):
        original, _ = recorded_overlay()
        before = original[patch.IMAGE]; after = self.changed(patch.IMAGE)
        for start, end in [("ImageBitmap::ImageBitmap(ImageData* data,", "ImageBitmap::ImageBitmap(ImageBitmap* bitmap,"),
            ("ImageBitmap::ImageBitmap(HTMLVideoElement* video,", "ImageBitmap::ImageBitmap(HTMLCanvasElement* canvas,")]:
            self.assertEqual(before[before.index(start):before.index(end)], after[after.index(start):after.index(end)])
        self.assertEqual(after.count("input = AccountCanvasExportSnapshot(std::move(input));"), 2)

    def test_canvas_capture_uses_a_protected_snapshot_without_disabling_rendering_acceleration(self):
        source = self.changed(patch.HTML)
        self.assertIn("if (!account_canvas_projection && context_", source)
        self.assertIn("!account_fingerprint->UsesNativeReadbacks()", source)
        self.assertIn("listener->GetNewFrameCallback(), account_canvas_projection", source)
        self.assertIn("source_image = AccountCanvasExportSnapshot(std::move(source_image))", source)
        self.assertIn("copier_->Convert(source_image", source)
        self.assertNotIn("SetAccelerationDisabled", source)

    def test_transfer_keeps_fail_closed_lifecycle_and_origin(self):
        source = self.changed(patch.OFFSCREEN)
        self.assertIn("auto snapshot = AccountCanvasExportSnapshot(image->BitmapImage())", source)
        self.assertIn("image->close();", source)
        helper = (patch.HERE / "account_canvas_transfer.cc").read_text()
        self.assertIn("CopyPixelsForAccountFingerprint(original.pixmap(), &protected_pixels)", helper)
        self.assertIn("source->GetHdrMetadata()", helper)
        self.assertIn("SetOriginClean(source->OriginClean())", helper)
        self.assertIn("info.alphaType()", helper)

    def test_provenance_survives_crops_clones_worker_wire_and_both_readback_completions(self):
        bitmap = self.changed("third_party/blink/renderer/platform/graphics/static_bitmap_image_transform.cc")
        self.assertIn("media::OffsetAccountCanvasOrigin(*source->AccountCanvasOrigin(), options.source_rect.origin())", bitmap)
        self.assertIn("result->SetAccountCanvasOrigin(origin.value_or(gfx::Point()))", bitmap)
        source = self.changed(patch.WEB)
        self.assertIn("contents.ByteSpanShared()", source)
        self.assertIn("AccountCanvasVideoReadback(local_frame->metadata().account_canvas_origin", source)
        self.assertIn("frame->metadata().account_canvas_origin = To<StaticBitmapImage>(image.get())->AccountCanvasOrigin()", source)
        decoder = self.changed("third_party/blink/renderer/bindings/core/v8/serialization/v8_script_value_deserializer.cc")
        self.assertIn("account_canvas_origin || !ReadUint32(&x)", decoder)
        self.assertIn("bitmap->BitmapImage()->SetAccountCanvasOrigin(account_canvas_origin)", decoder)
        wire = self.changed("third_party/blink/public/mojom/messaging/static_bitmap_image.mojom")
        self.assertLess(wire.index("AcceleratedStaticBitmapImage accelerated_image;"), wire.index("AccountCanvasBitmap account_canvas_bitmap;"))
        self.assertIn("mojo_base.mojom.BigBuffer pixel_data;", wire)
        self.assertIn("uint32 color_type;", wire)
        self.assertNotIn("skia.mojom.BitmapWithArbitraryBpp bitmap;", wire)

    def test_missing_and_unknown_entry_points_are_rejected(self):
        with self.assertRaises(ValueError): patch.apply(patch.WEB, "missing")
        with self.assertRaises(ValueError): patch.apply("unknown.cc", "")

if __name__ == "__main__": unittest.main()
