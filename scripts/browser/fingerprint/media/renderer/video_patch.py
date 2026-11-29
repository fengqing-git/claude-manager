"""Materialize managed camera frames before any track consumer sees them."""
from .edits import include, once, within
M = "third_party/blink/renderer/modules/mediastream/"
PATHS = tuple(M + name for name in ("video_track_adapter.h", "video_track_adapter.cc",
                                   "media_stream_video_source.cc", "media_stream_video_track.cc"))


def apply(path, source):
    if path == PATHS[0]:
        source = once(source, "#include <optional>", "#include <memory>\n#include <optional>")
        source = once(source, "class VideoTrackAdapterSettings;", "class VideoTrackAdapterSettings;\nclass AccountCameraCapture;")
        source = once(source, "bool is_video_desktop_capture_type);", "bool is_video_desktop_capture_type, bool account_camera = false,\n                    base::RepeatingClosure account_capture_error = {});")
        source = once(source, "  void DeliverBlackFrameOnVideoTaskRunner(", "  void DeliverAccountCameraFrame(scoped_refptr<media::VideoFrame> frame, base::TimeTicks time);\n\n  void DeliverBlackFrameOnVideoTaskRunner(")
        return once(source, "  const bool is_video_desktop_capture_type_;", "  const bool is_video_desktop_capture_type_;\n  const bool account_camera_;\n  const base::RepeatingClosure account_capture_error_;\n  bool account_capture_failed_ = false;\n  std::unique_ptr<AccountCameraCapture> account_capture_;")
    if path == PATHS[1]:
        source = include(source, path.replace(".cc", ".h"), M + "account_camera_capture.h")
        source = include(source, path.replace(".cc", ".h"), "third_party/blink/public/common/fingerprinting/account_media_profile.h")
        source = once(source, """    bool is_video_desktop_capture_type)
    : video_task_runner_(video_task_runner),
      is_video_desktop_capture_type_(is_video_desktop_capture_type),""", """    bool is_video_desktop_capture_type, bool account_camera, base::RepeatingClosure account_capture_error)
    : video_task_runner_(video_task_runner),
      is_video_desktop_capture_type_(is_video_desktop_capture_type),
      account_camera_(account_camera),
      account_capture_error_(std::move(account_capture_error)),""")
        def logical_settings(body):
            body = once(body, "const VideoTrackAdapterSettings& settings,", "const VideoTrackAdapterSettings& requested_settings,")
            return once(body, "  scoped_refptr<VideoFrameResolutionAdapter> adapter;", """  const double ratio = double{kAccountVideoWidth} / kAccountVideoHeight;
  const auto settings = account_camera_
      ? VideoTrackAdapterSettings(gfx::Size(kAccountVideoWidth, kAccountVideoHeight), ratio, ratio, kAccountVideoFrameRate)
      : requested_settings;
  scoped_refptr<VideoFrameResolutionAdapter> adapter;""")
        source = within(source, "void VideoTrackAdapter::AddTrackOnVideoTaskRunner(",
                        "void VideoTrackAdapter::RemoveTrack(", logical_settings)
        source = within(source, "void VideoTrackAdapter::DeliverFrameOnVideoTaskRunner(",
                        "void VideoTrackAdapter::DeliverBlackFrameOnVideoTaskRunner(",
            lambda body: once(body, "  bool is_device_rotated = false;", """  if (account_camera_) {
    if (account_capture_failed_) return;
    if (!account_capture_) {
      account_capture_ = std::make_unique<AccountCameraCapture>(
          ConvertToBaseRepeatingCallback(CrossThreadBindRepeating(
              &VideoTrackAdapter::DeliverAccountCameraFrame, WrapRefCounted(this))));
    }
    if (!account_capture_->Push(std::move(video_frame))) {
      account_capture_failed_ = true;
      account_capture_.reset();
      OnFrameDroppedOnVideoTaskRunner(media::VideoCaptureFrameDropReason::kResolutionAdapterConvertAndScaleFailed);
      if (account_capture_error_) account_capture_error_.Run();
    }
    return;
  }
  bool is_device_rotated = false;""") + """void VideoTrackAdapter::DeliverAccountCameraFrame(
    scoped_refptr<media::VideoFrame> frame, base::TimeTicks time) {
  DCHECK(video_task_runner_->RunsTasksInCurrentSequence());
  for (const auto& adapter : adapters_) adapter->DeliverFrame(frame, time, false);
}

""")
        source = within(source, "void VideoTrackAdapter::RemoveTrackOnVideoTaskRunner(",
                        "void VideoTrackAdapter::ReconfigureTrackOnVideoTaskRunner(",
                        lambda body: once(body, "\n}\n", "\n  if (adapters_.empty()) account_capture_.reset();\n}\n"))
        return within(source, "void VideoTrackAdapter::StopFrameMonitoringOnVideoTaskRunner() {",
                      "void VideoTrackAdapter::SetSourceFrameSizeOnVideoTaskRunner(",
                      lambda body: once(body, "  if (!monitoring_frame_rate_timer_) {", "  account_capture_.reset();\n  if (!monitoring_frame_rate_timer_) {"))
    if path == PATHS[2]:
        source = include(source, "third_party/blink/public/web/modules/mediastream/media_stream_video_source.h", "third_party/blink/public/common/fingerprinting/account_media_profile.h")
        return once(source, "video_task_runner(), IsVideoDesktopCaptureMediaType(device().type));", "video_task_runner(), IsVideoDesktopCaptureMediaType(device().type),\n        AccountMediaProfileConfigured() && device().type == mojom::MediaStreamType::DEVICE_VIDEO_CAPTURE,\n        base::BindPostTaskToCurrentDefault(blink::BindRepeating(&MediaStreamVideoSource::StopSource, GetWeakPtr())));")
    if path == PATHS[3]:
        source = include(source, path.replace(".cc", ".h"), "third_party/blink/public/common/fingerprinting/account_media_profile.h")
        return once(source, "  settings.device_scale_factor = device_scale_factor_;", """  settings.device_scale_factor = device_scale_factor_;
  if (AccountMediaProfileConfigured() && source_->device().type == mojom::MediaStreamType::DEVICE_VIDEO_CAPTURE) {
    settings.width = kAccountVideoWidth;
    settings.height = kAccountVideoHeight;
    settings.aspect_ratio = double{kAccountVideoWidth} / kAccountVideoHeight;
    settings.frame_rate = kAccountVideoFrameRate;
    settings.facing_mode = MediaStreamTrackPlatform::FacingMode::kNone;
    settings.resize_mode = WebString::FromAscii(WebMediaStreamTrack::kResizeModeRescale);
    settings.physical_frame_size.reset(); settings.device_scale_factor.reset();
  }""")
    raise ValueError("Unknown camera adaptation target")
