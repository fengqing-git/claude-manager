"""Keep physical caches, choose one backing device, and project public enumeration."""


def apply(source, once):
    source = once(source, """  EnumerationRequest(const BoolDeviceTypes& requested_types,
                     EnumerationCallback callback)
      : callback(std::move(callback)) {""", """  EnumerationRequest(const BoolDeviceTypes& requested_types,
                     EnumerationCallback callback, bool rank_before_filter)
      : callback(std::move(callback)), account_rank_before_filter(rank_before_filter) {""")
    source = once(source, """  EnumerationCallback callback;
};""", """  EnumerationCallback callback;
  bool account_rank_before_filter;
};""")
    source = once(source, """void MediaDevicesManager::EnumerateDevices(
    const BoolDeviceTypes& requested_types,
    EnumerationCallback callback,
    uint64_t request_id) {""", """void MediaDevicesManager::EnumerateDevices(
    const BoolDeviceTypes& requested_types,
    EnumerationCallback callback,
    uint64_t request_id) {
  EnumerateDevicesInternal(requested_types, std::move(callback), request_id, false);
}

void MediaDevicesManager::EnumerateDevicesInternal(
    const BoolDeviceTypes& requested_types,
    EnumerationCallback callback,
    uint64_t request_id, bool account_rank_before_filter) {""")
    source = once(source, """  client_requests_.emplace_back(requested_types, std::move(callback));""", """  client_requests_.emplace_back(requested_types, std::move(callback),
                                account_rank_before_filter);""")
    source = once(source, """  EnumerateDevices(
      requested_types,
      base::BindPostTask(""", """  EnumerateDevicesInternal(
      requested_types,
      base::BindPostTask(""")
    source = once(source, """              base::BindPostTaskToCurrentDefault(std::move(callback)))),
      request_id);""", """              base::BindPostTaskToCurrentDefault(std::move(callback)))),
      request_id, true);""")
    source = once(source, """  if (!browser_context) {
    std::move(callback).Run(enumeration);
    return;
  }""", """  if (!browser_context) {
    auto account_snapshot = enumeration;
    if (blink::AccountMediaProfileConfigured()) {
      for (size_t index = 0; index < account_snapshot.size(); ++index) {
        account_snapshot[index] = AccountMediaDefaultDevices(
            static_cast<MediaDeviceType>(index), account_snapshot[index]);
      }
    }
    std::move(callback).Run(account_snapshot);
    return;
  }""")
    source = once(source, """  std::move(callback).Run(ranked_enumeration);""", """  if (blink::AccountMediaProfileConfigured()) {
    for (size_t index = 0; index < ranked_enumeration.size(); ++index) {
      const auto type = static_cast<MediaDeviceType>(index);
      if (requested_types[index] && type != MediaDeviceType::kMediaAudioOutput) {
        AccountMediaRememberPreferredDevice(type, ranked_enumeration[index]);
      }
      ranked_enumeration[index] = AccountMediaDefaultDevices(type, ranked_enumeration[index]);
    }
  }
  std::move(callback).Run(ranked_enumeration);""")
    source = once(source, "      std::move(request.callback).Run(current_snapshot_);", """      if (blink::AccountMediaProfileConfigured() && !request.account_rank_before_filter) {
        auto account_snapshot = current_snapshot_;
        for (size_t index = 0; index < account_snapshot.size(); ++index) {
          account_snapshot[index] = AccountMediaDefaultDevices(
              static_cast<MediaDeviceType>(index), account_snapshot[index]);
        }
        std::move(request.callback).Run(account_snapshot);
      } else {
        std::move(request.callback).Run(current_snapshot_);
      }""")
    source = once(source, "  return current_snapshot_[static_cast<size_t>(type)];", """  return AccountMediaDefaultDevices(
      type, current_snapshot_[static_cast<size_t>(type)]);""")
    source = once(source, """          has_permissions[i], salt_and_origin, device_info));""", """          has_permissions[i], salt_and_origin,
          AccountMediaExposedDeviceInfo(static_cast<MediaDeviceType>(i), device_info)));""")
    source = once(source, """                  /*has_permission=*/true, salt_and_origin, enum_device));""", """                  /*has_permission=*/true, salt_and_origin,
                  AccountMediaExposedDeviceInfo(MediaDeviceType::kMediaAudioOutput,
                                                enum_device)));""")
    source = once(source, """      TranslateMediaDeviceInfoArray(has_permission, salt_and_origin,
                                    enumeration[static_cast<size_t>(type)]));""", """      TranslateMediaDeviceInfoArray(has_permission, salt_and_origin,
          AccountMediaExposedDevices(type, enumeration[static_cast<size_t>(type)])));""")
    source = once(source, """         is_video_with_good_group_ids);
    current_snapshot_[static_cast<size_t>(type)] = new_snapshot;""", """         is_video_with_good_group_ids);
    if (blink::AccountMediaProfileConfigured()) {
      need_update_device_change_subscribers = cache_is_populated_[static_cast<size_t>(type)] &&
          AccountMediaAvailabilityChanged(type, old_snapshot, new_snapshot);
    }
    current_snapshot_[static_cast<size_t>(type)] = new_snapshot;""")
    source = once(source, """    capabilities->device_id = hashed_device_info.device_id;
    capabilities->parameters =""", """    capabilities->device_id = hashed_device_info.device_id;
    if (blink::AccountMediaProfileConfigured()) {
      capabilities->group_id = hashed_device_info.group_id;
    }
    capabilities->parameters =""")
    source = once(source, """  CHECK(capabilities->parameters.IsValid(), base::NotFatalUntil::M155);""", """  AccountMediaPublicAudioCapabilities(capabilities.get());
  CHECK(capabilities->parameters.IsValid(), base::NotFatalUntil::M155);""")
    source = once(source, """    video_input_capabilities.push_back(std::move(capabilities));""", """    if (blink::AccountMediaProfileConfigured()) {
      capabilities->group_id = translated_device_infos[i].group_id;
    }
    AccountMediaPublicVideoCapabilities(capabilities.get());
    video_input_capabilities.push_back(std::move(capabilities));""")
    return source


def apply_header(source, once):
    if "EnumerateDevicesInternal(" in source:
        raise ValueError("Account media browser header is already patched")
    return once(source, """  struct EnumerationRequest;
""", """  struct EnumerationRequest;
  void EnumerateDevicesInternal(const BoolDeviceTypes& requested_types,
                                EnumerationCallback callback, uint64_t request_id,
                                bool account_rank_before_filter);
""")
