// Copyright Claude Manager contributors. SPDX-License-Identifier: Apache-2.0
#ifndef THIRD_PARTY_BLINK_RENDERER_MODULES_IMAGECAPTURE_ACCOUNT_CAPTURE_PHOTO_H_
#define THIRD_PARTY_BLINK_RENDERER_MODULES_IMAGECAPTURE_ACCOUNT_CAPTURE_PHOTO_H_
#include "media/capture/mojom/image_capture.mojom-blink.h"
#include "third_party/blink/renderer/bindings/core/v8/script_promise_resolver.h"
#include "third_party/blink/renderer/modules/modules_export.h"
namespace blink {
class Blob;
class ImageCaptureFrameGrabber;
class MediaStreamComponent;
class PhotoSettings;
MODULES_EXPORT media::mojom::blink::PhotoStatePtr AccountPhotoState();
MODULES_EXPORT void AccountTakePhoto(
    ImageCaptureFrameGrabber& grabber,
    MediaStreamComponent* component,
    ScriptPromiseResolver<Blob>* resolver,
    const PhotoSettings* settings,
    scoped_refptr<base::SingleThreadTaskRunner> task_runner,
    base::TimeDelta timeout);
}  // namespace blink
#endif
