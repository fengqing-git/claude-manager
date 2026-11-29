// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#include "third_party/blink/renderer/modules/imagecapture/account_capture_photo.h"

#include "third_party/blink/public/common/fingerprinting/account_media_profile.h"
#include "third_party/blink/renderer/bindings/core/v8/script_function.h"
#include "third_party/blink/renderer/bindings/modules/v8/v8_photo_settings.h"
#include "third_party/blink/renderer/core/dom/dom_exception.h"
#include "third_party/blink/renderer/core/fileapi/blob.h"
#include "third_party/blink/renderer/core/imagebitmap/image_bitmap.h"
#include "third_party/blink/renderer/modules/imagecapture/image_capture_frame_grabber.h"
#include "third_party/blink/renderer/platform/graphics/image_data_buffer.h"
namespace blink {
namespace {
class PhotoResolved final : public ThenCallable<ImageBitmap, PhotoResolved> {
 public:
  explicit PhotoResolved(ScriptPromiseResolver<Blob>* resolver)
      : resolver_(resolver) {}
  void React(ScriptState*, ImageBitmap* bitmap) {
    Vector<unsigned char> encoded;
    auto image = bitmap->BitmapImage();
    auto pixels = ImageDataBuffer::Create(std::move(image));
    bitmap->close();
    if (!pixels || !pixels->EncodeImage(kMimeTypePng, 1.0, &encoded)) {
      resolver_->Reject(MakeGarbageCollected<DOMException>(
          DOMExceptionCode::kOperationError, "Camera photo encoding failed"));
      return;
    }
    resolver_->Resolve(Blob::Create(encoded, "image/png"));
  }
  void Trace(Visitor* visitor) const override {
    visitor->Trace(resolver_);
    ThenCallable<ImageBitmap, PhotoResolved>::Trace(visitor);
  }

 private:
  const Member<ScriptPromiseResolver<Blob>> resolver_;
};
class PhotoRejected final : public ThenCallable<IDLAny, PhotoRejected> {
 public:
  explicit PhotoRejected(ScriptPromiseResolver<Blob>* resolver)
      : resolver_(resolver) {}
  void React(ScriptState*, ScriptValue value) { resolver_->Reject(value); }
  void Trace(Visitor* visitor) const override {
    visitor->Trace(resolver_);
    ThenCallable<IDLAny, PhotoRejected>::Trace(visitor);
  }

 private:
  const Member<ScriptPromiseResolver<Blob>> resolver_;
};
}  // namespace
media::mojom::blink::PhotoStatePtr AccountPhotoState() {
  auto state = media::mojom::blink::PhotoState::New();
  auto empty = [] { return media::mojom::blink::Range::New(0, 0, 0, 0); };
  state->exposure_compensation = empty();
  state->exposure_time = empty();
  state->color_temperature = empty();
  state->iso = empty();
  state->brightness = empty();
  state->contrast = empty();
  state->saturation = empty();
  state->sharpness = empty();
  state->focus_distance = empty();
  state->pan = empty();
  state->tilt = empty();
  state->zoom = empty();
  state->height = media::mojom::blink::Range::New(
      kAccountVideoHeight, kAccountVideoHeight, kAccountVideoHeight, 0);
  state->width = media::mojom::blink::Range::New(
      kAccountVideoWidth, kAccountVideoWidth, kAccountVideoWidth, 0);
  state->red_eye_reduction = media::mojom::blink::RedEyeReduction::NEVER;
  state->fill_light_mode.push_back(media::mojom::blink::FillLightMode::OFF);
  return state;
}
void AccountTakePhoto(ImageCaptureFrameGrabber& grabber,
                      MediaStreamComponent* component,
                      ScriptPromiseResolver<Blob>* resolver,
                      const PhotoSettings* settings,
                      scoped_refptr<base::SingleThreadTaskRunner> task_runner,
                      base::TimeDelta timeout) {
  if ((settings->hasImageWidth() &&
       settings->imageWidth() != kAccountVideoWidth) ||
      (settings->hasImageHeight() &&
       settings->imageHeight() != kAccountVideoHeight) ||
      settings->hasRedEyeReduction() ||
      (settings->hasFillLightMode() &&
       settings->fillLightMode().AsEnum() != V8FillLightMode::Enum::kOff)) {
    resolver->Reject(MakeGarbageCollected<DOMException>(
        DOMExceptionCode::kNotSupportedError,
        "Unsupported virtual camera photo setting"));
    return;
  }
  auto* inner = MakeGarbageCollected<ScriptPromiseResolver<ImageBitmap>>(
      resolver->GetScriptState());
  inner->Promise().Then(resolver->GetScriptState(),
                        MakeGarbageCollected<PhotoResolved>(resolver),
                        MakeGarbageCollected<PhotoRejected>(resolver));
  grabber.GrabFrame(component, inner, std::move(task_runner), timeout);
}
}  // namespace blink
