"""Adapt only managed microphone tracks after the native source capture stage."""
from .edits import include, once
P = "third_party/blink/renderer/platform/mediastream/"
GUM = "third_party/blink/renderer/modules/mediastream/user_media_processor.cc"
SOURCE_HEADER = P + "media_stream_audio_source.h"
PATHS = tuple(P + name for name in ("media_stream_audio_track.h", "media_stream_audio_track.cc", "media_stream_audio_source.cc")) + (GUM, SOURCE_HEADER)


def apply(path, source):
    if path == PATHS[0]:
        source = include(source, P + "media_stream_audio_track.h", P + "account_audio_capture.h") if '#include "' + P + 'media_stream_audio_track.h"' in source else once(source, 'namespace media {', '#include "' + P + 'account_audio_capture.h"\n\nnamespace media {')
        source = once(source, "explicit MediaStreamAudioTrack(bool is_local_track);", "explicit MediaStreamAudioTrack(bool is_local_track, bool account_microphone = false,\n                                 base::RepeatingClosure account_capture_error = {});")
        source = once(source, "  media::AudioParameters GetOutputFormat() const;", "  media::AudioParameters GetOutputFormat() const;\n  void GetSettings(MediaStreamTrackPlatform::Settings& settings) const override;")
        source = once(source, "  void UpdateFrameStats(", "  void DeliverCapturedAudio(const media::AudioBus& audio_bus, base::TimeTicks reference_time,\n                            const media::AudioGlitchInfo& glitch_info);\n\n  void UpdateFrameStats(")
        source = once(source, "  friend class MediaStreamAudioSource;", "  friend class MediaStreamAudioSource;\n  friend class AccountAudioCaptureTrackTest;")
        return once(source, "  // While false, silent audio is delivered to the sinks.", "  const bool account_microphone_;\n  const base::RepeatingClosure account_capture_error_;\n  bool account_capture_failed_ = false;\n  std::unique_ptr<AccountAudioCapture> account_capture_;\n\n  // While false, silent audio is delivered to the sinks.")
    if path == PATHS[1]:
        source = include(source, path.replace(".cc", ".h"), "base/functional/bind.h")
        source = once(source, "MediaStreamAudioTrack::MediaStreamAudioTrack(bool is_local_track)\n    : MediaStreamTrackPlatform(is_local_track), is_enabled_(1)", "MediaStreamAudioTrack::MediaStreamAudioTrack(bool is_local_track, bool account_microphone, base::RepeatingClosure account_capture_error)\n    : MediaStreamTrackPlatform(is_local_track), account_microphone_(account_microphone),\n      account_capture_error_(std::move(account_capture_error)), is_enabled_(1)")
        source = once(source, "  deliverer_.OnSetFormat(params);", """  if (account_microphone_) {
    account_capture_ = std::make_unique<AccountAudioCapture>(params);
    deliverer_.OnSetFormat(AccountAudioCapture::OutputFormat());
    return;
  }
  deliverer_.OnSetFormat(params);""")
        source = once(source, "void MediaStreamAudioTrack::OnData(", """void MediaStreamAudioTrack::GetSettings(MediaStreamTrackPlatform::Settings& settings) const {
  if (!account_microphone_) return;
  const auto params = AccountAudioCapture::OutputFormat();
  settings.sample_rate = params.sample_rate();
  settings.channel_count = params.channels();
  settings.sample_size = 16;
  settings.latency = params.GetBufferDuration().InSecondsF();
  settings.voice_isolation = false;
}

void MediaStreamAudioTrack::OnData(const media::AudioBus& audio_bus,
                                  base::TimeTicks reference_time,
                                  const media::AudioGlitchInfo& glitch_info) {
  if (account_capture_failed_) return;
  if (account_microphone_ && !account_capture_) return;
  if (account_capture_) {
    if (!account_capture_->Push(audio_bus, reference_time, glitch_info,
            base::BindRepeating(&MediaStreamAudioTrack::DeliverCapturedAudio, base::Unretained(this)))) {
      account_capture_failed_ = true;
      if (account_capture_error_) account_capture_error_.Run();
      return;
    }
    return;
  }
  DeliverCapturedAudio(audio_bus, reference_time, glitch_info);
}

void MediaStreamAudioTrack::DeliverCapturedAudio(""")
        return source
    if path == PATHS[2]:
        source = include(source, path.replace(".cc", ".h"), "third_party/blink/public/common/fingerprinting/account_media_profile.h")
        source = include(source, path.replace(".cc", ".h"), "base/task/bind_post_task.h")
        return once(source, "  return std::make_unique<MediaStreamAudioTrack>(is_local_source());", """  return std::make_unique<MediaStreamAudioTrack>(is_local_source(),
      AccountMediaProfileConfigured() && is_local_source() &&
      device().type == mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE,
      base::BindPostTask(GetTaskRunner(), blink::BindRepeating(&MediaStreamAudioSource::StopSource, GetWeakPtr())));""")
    if path == GUM:
        source = include(source, path.replace(".cc", ".h"), "third_party/blink/renderer/platform/wtf/uuid.h")
        source = once(source, """  auto platform_track =
      std::make_unique<MediaStreamAudioTrack>(true /* is_local_track */);""", """  const String track_id = CreateCanonicalUuidString();
  auto* audio_source = MediaStreamAudioSource::From(source);
  const bool account_microphone = AccountMediaProfileConfigured() &&
      audio_source->is_local_source() &&
      audio_source->device().type == mojom::MediaStreamType::DEVICE_AUDIO_CAPTURE;
  auto platform_track = account_microphone
      ? audio_source->CreateMediaStreamAudioTrack(track_id.Utf8())
      : std::make_unique<MediaStreamAudioTrack>(true /* is_local_track */);""")
        return once(source, """      MakeGarbageCollected<MediaStreamComponentImpl>(source,
                                                     std::move(platform_track));""", """      MakeGarbageCollected<MediaStreamComponentImpl>(track_id, source,
                                                     std::move(platform_track));""")
    if path == SOURCE_HEADER:
        return once(source, " private:\n  // MediaStreamSource override.",
                    " private:\n  friend class AccountAudioCaptureTrackTest;\n\n  // MediaStreamSource override.")
    raise ValueError("Unknown microphone adaptation target")
