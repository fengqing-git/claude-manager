"""Keep negotiated effects, capture processing and published AEC modes consistent."""
from .edits import include, once, within
M = "third_party/blink/renderer/modules/mediastream/"
PATHS = (M + "media_stream_audio_processing_layout.h", M + "media_stream_constraints_util_audio.cc",
         M + "user_media_processor.cc", "media/base/audio_parameters.h",
         "media/base/audio_parameters.cc", "media/audio/apple/audio_low_latency_input.cc",
         "media/webrtc/audio_processor.cc", M + "processed_local_audio_source.cc", M + "media_stream_audio_processing_layout.cc")


def apply(path, source):
    if path == PATHS[0]:
        return once(source, "  static MediaStreamAudioProcessingLayout None();", """  static MediaStreamAudioProcessingLayout None();
  static MediaStreamAudioProcessingLayout MakeForAccountDevice(
      const AudioProcessingProperties& properties, int physical_effects, int channels);""")
    if path == PATHS[1]:
        source = once(source, "      : device_parameters_(capability.Parameters()) {", """      : device_parameters_(capability.Parameters()) {
    if (AccountMediaProfileConfigured() && stream_type == mojom::blink::MediaStreamType::DEVICE_AUDIO_CAPTURE)
      device_parameters_.set_effects(media::AudioParameters::NO_EFFECTS);""")
        source = once(source, "      if (EchoCanceller::IsSystemWideAecAvailable(\n              device_parameters.effects())) {", """      if (!(AccountMediaProfileConfigured() && api == AudioCaptureApi::kGumMicrophone) &&
          EchoCanceller::IsSystemWideAecAvailable(device_parameters.effects())) {""")
        return once(source, """    mojom::blink::MediaStreamType type) {
  Vector<EchoCancellationMode> result""", """    mojom::blink::MediaStreamType type) {
  if (AccountMediaProfileConfigured() && type == mojom::blink::MediaStreamType::DEVICE_AUDIO_CAPTURE)
    return AccountAudioEchoCapabilities();
  Vector<EchoCancellationMode> result""")
    if path == PATHS[2]:
        source = once(source, "  if (processing_layout && processing_layout->NeedWebrtcAudioProcessing()) {", """  const bool account_microphone = AccountMediaProfileConfigured() &&
      device.type == mojom::blink::MediaStreamType::DEVICE_AUDIO_CAPTURE;
  if (account_microphone) {
    processing_layout.emplace(MediaStreamAudioProcessingLayout::MakeForAccountDevice(
        current_request_info_->audio_capture_settings().audio_processing_properties(),
        device.input.effects(), current_request_info_->audio_capture_settings().num_channels()));
  }
  if (processing_layout && processing_layout->NeedWebrtcAudioProcessing()) {""")
        return once(source, """  MediaStreamAudioProcessingLayout local_source_processing_layout =
      processing_layout""", """  MediaStreamAudioProcessingLayout local_source_processing_layout =
      account_microphone ? *processing_layout : processing_layout""")
    if path == PATHS[3]:
        return once(source, "    DEEP_NOISE_SUPPRESSION = 1 << 20,  // Also called Voice Focus on Windows.", """    DEEP_NOISE_SUPPRESSION = 1 << 20,  // Also called Voice Focus on Windows.
    // Internal per-stream policy; not a hardware processing capability.
    ACCOUNT_ISOLATED_CAPTURE = 1 << 21,""")
    if path == PATHS[4]:
        return once(source, "  std::string result;\n  for (size_t i = 0; i < effects.size(); ++i) {", """  if (mask & AudioParameters::ACCOUNT_ISOLATED_CAPTURE) {
    effects.push_back("ACCOUNT_ISOLATED_CAPTURE");
  }
  std::string result;
  for (size_t i = 0; i < effects.size(); ++i) {""")
    if path == PATHS[5]:
        return once(source, "  if (!use_voice_processing_ &&\n      !(input_params_.effects() & AudioParameters::NOISE_SUPPRESSION)", """  if (!use_voice_processing_ &&
      !(input_params_.effects() & AudioParameters::ACCOUNT_ISOLATED_CAPTURE) &&
      !(input_params_.effects() & AudioParameters::NOISE_SUPPRESSION)""")
    if path == PATHS[6]:
        source = include(source, "media/webrtc/audio_processor.h", "media/webrtc/account_capture_processing.h")
        return once(source, """          settings, neural_residual_echo_estimator_model);

  return std::make_unique<AudioProcessor>(""", """          settings, neural_residual_echo_estimator_model);
  if (webrtc_audio_processing && (input_format.effects() & AudioParameters::ACCOUNT_ISOLATED_CAPTURE)) {
    auto config = webrtc_audio_processing->GetConfig();
    ConfigureAccountCaptureProcessing(input_format, config);
    webrtc_audio_processing->ApplyConfig(config);
  }

  return std::make_unique<AudioProcessor>(""")
    if path == PATHS[7]:
        source = once(source, """  new_source->SetAutomaticGainControl(
      processing_layout_.webrtc_processing_settings().automatic_gain_control);""", """  new_source->SetAutomaticGainControl(
      !(audio_capture_params.effects() & media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE) &&
      processing_layout_.webrtc_processing_settings().automatic_gain_control);""")
        source = once(source, "void ProcessedLocalAudioSource::SetVolume(double volume) {", """void ProcessedLocalAudioSource::SetVolume(double volume) {
  if (device().input.effects() & media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE) return;""")
        return once(source, "  if (new_volume) {", """  if (new_volume && !(device().input.effects() & media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE)) {""")
    if path == PATHS[8]:
        return once(source, "bool MediaStreamAudioProcessingLayout::NeedApmInAudioService() const {", """bool MediaStreamAudioProcessingLayout::NeedApmInAudioService() const {
  if (platform_effects_ & media::AudioParameters::ACCOUNT_ISOLATED_CAPTURE) return false;""")
    raise ValueError("Unknown managed software AEC target")
