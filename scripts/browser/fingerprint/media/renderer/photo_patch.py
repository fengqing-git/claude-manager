"""Produce basic photos from the already-adapted genuine camera track."""
from .edits import include, once, within
M = "third_party/blink/renderer/modules/"
PATHS = (M + "imagecapture/image_capture.cc",)
GUARD = "IsAccountCamera(stream_track_->Component())"


def apply(path, source):
    if path not in PATHS: raise ValueError("Unknown virtual camera photo target")
    source = include(source, path.replace(".cc", ".h"), M + "imagecapture/account_capture_photo.h")
    source = include(source, path.replace(".cc", ".h"), M + "mediastream/account_capture_capabilities.h")
    source = within(source, "ScriptPromise<Blob> ImageCapture::takePhoto(", "ScriptPromise<ImageBitmap> ImageCapture::grabFrame(",
        lambda body: once(body, "  if (!service_.is_bound()) {", """  if (""" + GUARD + """ ) {
    if (!frame_grabber_) frame_grabber_ = base::MakeRefCounted<ImageCaptureFrameGrabber>();
    AccountTakePhoto(*frame_grabber_, stream_track_->Component(), resolver, photo_settings,
        ExecutionContext::From(script_state)->GetTaskRunner(TaskType::kDOMManipulation), grab_frame_timeout_);
    return promise;
  }
  if (!service_.is_bound()) {"""))
    source = within(source, "void ImageCapture::GetMojoPhotoState(", "void ImageCapture::OnMojoGetPhotoState(",
        lambda body: once(body, "  if (!service_.is_bound()) {", """  if (""" + GUARD + """ ) {
    service_requests_.insert(resolver);
    OnMojoGetPhotoState(resolver, std::move(resolver_cb), false, AccountPhotoState());
    return;
  }
  if (!service_.is_bound()) {"""))
    source = once(source, """  if (!photo_state) {
    std::move(initialized_callback).Run();""", """  if (""" + GUARD + """) photo_state = AccountPhotoState();
  if (!photo_state) {
    std::move(initialized_callback).Run();""")
    source = within(source, "void ImageCapture::SetMediaTrackConstraints(", "void ImageCapture::SetVideoTrackDeviceSettingsFromTrack(",
        lambda body: once(once(body, "if (!service_.is_bound()) {", "if (!service_.is_bound() && !" + GUARD + ") {"), "  service_requests_.insert(resolver);", """  if (""" + GUARD + """) {
    resolver->DowncastTo<IDLUndefined>()->Resolve();
    return;
  }
  service_requests_.insert(resolver);"""))
    return source
