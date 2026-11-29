"""The one virtual output follows the actual system default while retaining permissions."""


def apply(source, once):
    source = once(source, """  std::string hashed_device_id =
      GetHMACForRawMediaDeviceID(salt_and_origin, raw_device_id);
  trace_scope->StartedGettingAudioParameters(raw_device_id);
  audio_system_->GetOutputStreamParameters(
      raw_device_id,
      base::BindOnce(&AudioOutputAuthorizationHandler::DeviceParametersReceived,
                     weak_factory_.GetWeakPtr(), std::move(trace_scope),
                     std::move(cb), hashed_device_id, raw_device_id));""", """  const std::string physical_output = blink::AccountMediaProfileConfigured()
      ? media::AudioDeviceDescription::kDefaultDeviceId : raw_device_id;
  std::string hashed_device_id = AccountMediaDeviceHmac(
      MediaDeviceType::kMediaAudioOutput, salt_and_origin, physical_output);
  trace_scope->StartedGettingAudioParameters(physical_output);
  audio_system_->GetOutputStreamParameters(
      physical_output,
      base::BindOnce(&AudioOutputAuthorizationHandler::DeviceParametersReceived,
                     weak_factory_.GetWeakPtr(), std::move(trace_scope),
                     std::move(cb), hashed_device_id, physical_output));""")
    return once(source, """    if (DoesRawMediaDeviceIDMatchHMAC(salt_and_origin, device_id,
                                      device_info.device_id)) {""", """    if (AccountMediaDeviceMatches(MediaDeviceType::kMediaAudioOutput,
                                   salt_and_origin, device_id, device_info.device_id)) {""")


def apply_aec(source, once):
    return once(source, """    if (DoesRawMediaDeviceIDMatchHMAC(salt_and_origin, device_id,
                                      device_info.device_id)) {""", """    if (AccountMediaDeviceMatches(MediaDeviceType::kMediaAudioOutput,
                                   salt_and_origin, device_id, device_info.device_id)) {""")
