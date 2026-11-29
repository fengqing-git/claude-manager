"""Project only tagged Canvas readback after native format/color conversion."""
from ..media.renderer.edits import include, once, within
W = "third_party/blink/renderer/modules/webcodecs/"
C = "third_party/blink/renderer/core/html/canvas/html_canvas_element.cc"
PATHS = (W + "video_frame.cc", C)


def apply(path, source):
    if path == C:
        return once(source, '        base::SplitOnceCallback(listener->GetNewFrameCallback());', '''        base::SplitOnceCallback(base::BindOnce(
            [](CanvasDrawListener::NewFrameCallback callback, bool account_canvas,
               scoped_refptr<media::VideoFrame> frame) {
              if (frame && account_canvas) frame->metadata().account_canvas_origin = gfx::Point();
              std::move(callback).Run(std::move(frame));
            }, listener->GetNewFrameCallback(), account_canvas_projection));''')
    if path != PATHS[0]: raise ValueError("Unknown Canvas video readback target")
    source = include(source, W + "video_frame.h", W + "account_canvas_video_readback.h")
    source = once(source, '  const auto paint_image = image->PaintImageForCurrentFrame();', '''  if (image->IsStaticBitmapImage() && To<StaticBitmapImage>(image.get())->AccountCanvasOrigin()) {
    image = AccountCanvasFrameSnapshot(To<StaticBitmapImage>(image.get()));
    if (!image) {
      exception_state.ThrowDOMException(DOMExceptionCode::kOperationError, "Canvas export failed");
      return nullptr;
    }
  }
  const auto paint_image = image->PaintImageForCurrentFrame();''')
    source = once(source, '  frame->set_color_space(gfx_color_space);', '''  if (image->IsStaticBitmapImage()) {
    frame->metadata().account_canvas_origin = To<StaticBitmapImage>(image.get())->AccountCanvasOrigin();
  }
  frame->set_color_space(gfx_color_space);''')
    source = once(source, '         VideoFrameLayout dest_layout, bool success) {', '''         VideoFrameLayout dest_layout, std::optional<gfx::Point> origin,
         gfx::Rect rect, bool success) {
        if (success) success = AccountCanvasVideoReadback(origin, rect, dest_layout, contents.ByteSpanShared());''')
    source = once(source, '               MakeUnwrappingCrossThreadHandle(resolver), dest_layout);', '''               MakeUnwrappingCrossThreadHandle(resolver), dest_layout,
               frame->metadata().account_canvas_origin, frame->visible_rect());''')
    source = once(source, '''  return ToResolvedPromise<IDLSequence<PlaneLayout>>(
      script_state, ConvertLayout(dest_layout));''', '''  if (!AccountCanvasVideoReadback(local_frame->metadata().account_canvas_origin,
                                  src_rect, dest_layout, buffer)) {
    exception_state.ThrowDOMException(DOMExceptionCode::kOperationError, "Canvas readback failed");
    return CopyToPromise();
  }
  return ToResolvedPromise<IDLSequence<PlaneLayout>>(
      script_state, ConvertLayout(dest_layout));''')
    # Cached SkImages are coded-sized; renderer snapshots are visible/display-sized.
    source = once(source, '''    return UnacceleratedStaticBitmapImage::Create(std::move(sk_img),
                                                  orientation_enum);''', '''    auto image = UnacceleratedStaticBitmapImage::Create(std::move(sk_img), orientation_enum);
    image->SetAccountCanvasOrigin(local_handle->frame()->metadata().account_canvas_origin);
    return image;''')
    source = within(source, 'scoped_refptr<Image> VideoFrame::GetSourceImageForCanvas(', 'bool VideoFrame::WouldTaintOrigin() const {',
        lambda body: once(body, '\n  return image;', '''  AccountCanvasTagVideoSnapshot(image.get(), *local_handle->frame());
  return image;'''))
    source = within(source, 'ScriptPromise<ImageBitmap> VideoFrame::CreateImageBitmap(', 'void VideoFrame::Trace(Visitor* visitor) const {',
        lambda body: once(body, '''    auto* image_bitmap = MakeGarbageCollected<ImageBitmap>(
        UnacceleratedStaticBitmapImage::Create(std::move(sk_img),
                                               orientation_enum),
        crop_rect, options);''', '''    auto snapshot = UnacceleratedStaticBitmapImage::Create(std::move(sk_img), orientation_enum);
    snapshot->SetAccountCanvasOrigin(local_handle->frame()->metadata().account_canvas_origin);
    auto* image_bitmap = MakeGarbageCollected<ImageBitmap>(snapshot, crop_rect, options);'''))
    return within(source, 'ScriptPromise<ImageBitmap> VideoFrame::CreateImageBitmap(', 'void VideoFrame::Trace(Visitor* visitor) const {',
        lambda body: once(body, '''  auto* image_bitmap =
      MakeGarbageCollected<ImageBitmap>(image, crop_rect, options);''', '''  AccountCanvasTagVideoSnapshot(image.get(), *local_handle->frame());
  auto* image_bitmap = MakeGarbageCollected<ImageBitmap>(image, crop_rect, options);'''))
