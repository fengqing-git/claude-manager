"""Project typed identities without replacing internal physical negotiation formats."""


def apply(source, once):
    source = once(source, """        GetHMACForRawMediaDeviceID(salt_and_origin, capabilities.device_id);""", """        AccountMediaDeviceHmac(MediaDeviceType::kMediaAudioInput,
                               salt_and_origin, capabilities.device_id);""")
    source = once(source, """    capabilities_ptr->group_id = GetHMACForRawMediaDeviceID(
        salt_and_origin, capabilities.group_id, /*use_group_salt=*/true);""", """    capabilities_ptr->group_id =
        AccountMediaGroupHmac(salt_and_origin, capabilities.group_id);""")
    source = once(source, """    std::string hmac_device_id =
        GetHMACForRawMediaDeviceID(salt_and_origin, device_info.device_id);""", """    std::string hmac_device_id =
        AccountMediaDeviceHmac(MediaDeviceType::kMediaVideoInput,
                               salt_and_origin, device_info.device_id);""")
    source = once(source, """    std::string hmac_group_id = GetHMACForRawMediaDeviceID(
        salt_and_origin, device_info.group_id, /*use_group_salt=*/true);""", """    std::string hmac_group_id =
        AccountMediaGroupHmac(salt_and_origin, device_info.group_id);""")
    source = once(source, """    capabilities->control_support = device_info.video_control_support;""", """    capabilities->control_support = AccountMediaExposedDeviceInfo(
        MediaDeviceType::kMediaVideoInput, device_info).video_control_support;""")
    source = once(source, """    capabilities->facing_mode = device_info.video_facing;""", """    capabilities->facing_mode = AccountMediaExposedDeviceInfo(
        MediaDeviceType::kMediaVideoInput, device_info).video_facing;""")
    source = once(source, """      std::string current_hashed_id =
          GetHMACForRawMediaDeviceID(salt_and_origin, device_info.device_id);""", """      std::string current_hashed_id =
          AccountMediaDeviceHmac(MediaDeviceType::kMediaAudioOutput,
                                 salt_and_origin, device_info.device_id);""")
    source = once(source, """  result->device_info = device_info;
  result->device_info.device_id =
      GetHMACForRawMediaDeviceID(salt_and_origin, device_info.device_id);
  result->device_info.group_id = GetHMACForRawMediaDeviceID(
      salt_and_origin, device_info.group_id, /*use_group_salt=*/true);""", """  result->device_info = AccountMediaExposedDeviceInfo(
      MediaDeviceType::kMediaAudioOutput, device_info);
  result->device_info.device_id = AccountMediaDeviceHmac(
      MediaDeviceType::kMediaAudioOutput, salt_and_origin, device_info.device_id);
  result->device_info.group_id = AccountMediaGroupHmac(salt_and_origin, device_info.group_id);""")
    return source
