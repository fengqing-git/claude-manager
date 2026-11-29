"""Resolve the virtual default before OS capture and preserve physical lifecycle checks."""


def region(source, begin, end, edit):
    if source.count(begin) != 1 or source.count(end) != 1:
        raise ValueError("Missing or ambiguous media stream function")
    before, _, remaining = source.partition(begin)
    body, _, after = remaining.partition(end)
    return before + begin + edit(body) + end + after


def apply(source, once):
    def removed(body):
        body = once(body, """    const DeviceRequest* request = labeled_request.second.get();""", """    const DeviceRequest* request = labeled_request.second.get();
    if (blink::AccountMediaProfileConfigured()) {
      const auto& raw = type == MediaDeviceType::kMediaAudioInput
          ? request->audio_raw_id() : request->video_raw_id();
      if (!raw || *raw != media_device_info.device_id) {
        continue;
      }
    }""")
        return once(body, """        const std::string source_id = GetHMACForRawMediaDeviceID(
            request->salt_and_origin, media_device_info.device_id);""", """        const std::string source_id = AccountMediaDeviceHmac(
            type, request->salt_and_origin, media_device_info.device_id);""")

    source = region(source, "void MediaStreamManager::StopRemovedDevice(",
                    "bool MediaStreamManager::RemoveInvalidDeviceIds(", removed)

    def resolve(body):
        return once(body, """  if (controls.device_ids.empty()) {
    return true;
  }""", """  if (blink::AccountMediaProfileConfigured()) {
    const auto type = controls.stream_type == MediaStreamType::DEVICE_AUDIO_CAPTURE
        ? MediaDeviceType::kMediaAudioInput : MediaDeviceType::kMediaVideoInput;
    const auto defaults = AccountMediaDefaultDevices(type, devices);
    if (defaults.empty()) {
      return false;
    }
    if (controls.device_ids.empty()) {
      device_ids->push_back(defaults.front().device_id);
      return true;
    }
    for (const auto& requested : controls.device_ids) {
      if (auto raw = AccountMediaResolveDeviceId(type, salt_and_origin, requested, defaults)) {
        device_ids->push_back(*raw);
      }
    }
    return !device_ids->empty();
  }
  if (controls.device_ids.empty()) {
    return true;
  }""")

    source = region(source, "bool MediaStreamManager::RemoveInvalidDeviceIds(",
                    "bool MediaStreamManager::GetEligibleCaptureDeviceids(", resolve)

    def translate(body):
        return once(body, """    MediaStreamDevice* device) const {
""", """    MediaStreamDevice* device) const {
  if (AccountMediaTranslateStreamDevice(request->salt_and_origin, device)) {
    return;
  }
""")

    source = region(source, "void MediaStreamManager::TranslateDeviceIdToSourceId(",
                    "void MediaStreamManager::StartEnumeration(", translate)

    def existing(body):
        body = once(body, """  std::string hashed_source_id =
      GetHMACForRawMediaDeviceID(new_request.salt_and_origin, new_device.id);""", """  MediaStreamDevice account_candidate = new_device;
  const bool is_account_device =
      AccountMediaTranslateStreamDevice(new_request.salt_and_origin, &account_candidate);
  std::string hashed_source_id = is_account_device ? account_candidate.id :
      GetHMACForRawMediaDeviceID(new_request.salt_and_origin, new_device.id);""")
        body = once(body, """    const DeviceRequest* request = labeled_request.second.get();""", """    const DeviceRequest* request = labeled_request.second.get();
    if (is_account_device) {
      const auto& raw = new_device.type == MediaStreamType::DEVICE_AUDIO_CAPTURE
          ? request->audio_raw_id() : request->video_raw_id();
      if (!raw || *raw != new_device.id) {
        continue;
      }
    }""")
        anchor = "device.name == new_device.name"
        if body.count(anchor) != 2:
            raise ValueError("Missing media stream name comparison")
        return body.replace(anchor, "device.name == (is_account_device ? account_candidate.name : new_device.name)")

    source = region(source, "bool MediaStreamManager::FindExistingRequestedDevice(",
                    "void MediaStreamManager::FinalizeGenerateStreams(", existing)
    return once(source, """        if (FindExistingRequestedDevice(*request, device, &device, &state)) {
          SetRequestDevice(""", """        const std::string account_physical_id = device.id;
        if (FindExistingRequestedDevice(*request, device, &device, &state)) {
          if (blink::AccountMediaProfileConfigured()) {
            if (device.type == MediaStreamType::DEVICE_AUDIO_CAPTURE) {
              request->SetAudioRawId(account_physical_id);
            } else if (device.type == MediaStreamType::DEVICE_VIDEO_CAPTURE) {
              request->SetVideoRawId(account_physical_id);
            }
          }
          SetRequestDevice(""")
